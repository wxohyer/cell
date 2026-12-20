//! Persistent ordered index. Updated paths own new nodes; untouched Arc nodes
//! keep their exact object reference. Cold loading is explicit and bounded.
use super::*;
use cell_storage::AsyncStorage;
use db::{BlobId, ProjectId};
use std::{
    collections::BTreeSet,
    future::Future,
    pin::Pin,
    sync::{Arc, OnceLock},
};
const LEAF: usize = 16;
const _: () = assert!(
    MAX_ACTIVE_AUTHORS <= LEAF,
    "owner profile requires complete single-leaf proofs"
);
pub(super) const MAX_COUNT: u64 = 262_144;
#[derive(Clone, Default)]
pub(crate) struct Index(Option<Arc<Node>>);
pub(super) struct Node {
    body: Body,
    min: String,
    max: String,
    count: u64,
    logical_bytes: u128,
    height: u32,
    stored: OnceLock<ObjectRef>,
}
/// Exact loaded subtrees scoped to a top-level Ready cold audit. Stored
/// nodes are immutable; no receipt is borrowed across projects or opens.
#[derive(Default)]
pub(crate) struct ReadyIndexCache {
    nodes: super::history_ledger::AppendOnlyReuseMap<BlobId, Arc<Node>>,
    pub(crate) used: bool,
    hits: u64,
}
impl ReadyIndexCache {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(crate) fn hits(&self) -> u64 {
        self.hits
    }
}

enum Body {
    Leaf(Vec<(String, ObjectRef)>),
    Branch(Arc<Node>, Arc<Node>),
}
fn bound_add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| budget("index bound addition overflow"))
}
fn bound_usize(value: usize) -> Result<u64> {
    u64::try_from(value).map_err(|_| budget("index bound usize overflow"))
}
fn bound_sum(values: impl IntoIterator<Item = u64>) -> Result<u64> {
    values.into_iter().try_fold(0, bound_add)
}

fn finish_node(node: Node, b: &mut Budget) -> Result<Arc<Node>> {
    // 只扫描本节点最多16个key或branch的3个key。计费发生在转义长度扫描前，
    // 不遍历子树；子树投影和驻留费用直接读不可变摘要。
    let key_bytes = match &node.body {
        Body::Leaf(entries) => entries
            .iter()
            .try_fold(0, |sum, (key, _)| bound_add(sum, bound_usize(key.len())?))?,
        Body::Branch(_, right) => bound_sum([
            bound_usize(node.min.len())?,
            bound_usize(node.max.len())?,
            bound_usize(right.min.len())?,
        ])?,
    };
    b.work(key_bytes)?;
    Ok(Arc::new(node))
}
fn leaf(entries: Vec<(String, ObjectRef)>, b: &mut Budget) -> Result<Arc<Node>> {
    require(
        !entries.is_empty() && entries.len() <= LEAF,
        "index leaf size",
    )?;
    finish_node(
        Node {
            min: entries[0].0.clone(),
            max: entries[entries.len() - 1].0.clone(),
            count: entries.len() as u64,
            logical_bytes: entries.iter().try_fold(0u128, |sum, (_, value)| {
                sum.checked_add(value.length as u128)
                    .ok_or_else(|| budget("index logical overflow"))
            })?,
            height: 1,
            body: Body::Leaf(entries),
            stored: OnceLock::new(),
        },
        b,
    )
}
fn branch(a: Arc<Node>, c: Arc<Node>, b: &mut Budget) -> Result<Arc<Node>> {
    finish_node(
        Node {
            min: a.min.clone(),
            max: c.max.clone(),
            count: bound_add(a.count, c.count)?,
            logical_bytes: a
                .logical_bytes
                .checked_add(c.logical_bytes)
                .ok_or_else(|| budget("index logical overflow"))?,
            height: a
                .height
                .max(c.height)
                .checked_add(1)
                .ok_or_else(|| budget("index height overflow"))?,
            body: Body::Branch(a, c),
            stored: OnceLock::new(),
        },
        b,
    )
}
fn balanced(a: Arc<Node>, c: Arc<Node>, b: &mut Budget) -> Result<Arc<Node>> {
    if a.height > c.height + 1 {
        if let Body::Branch(x, y) = &a.body {
            if x.height >= y.height {
                return branch(x.clone(), branch(y.clone(), c, b)?, b);
            }
            if let Body::Branch(y1, y2) = &y.body {
                return branch(
                    branch(x.clone(), y1.clone(), b)?,
                    branch(y2.clone(), c, b)?,
                    b,
                );
            }
        }
    } else if c.height > a.height + 1 {
        if let Body::Branch(y, z) = &c.body {
            if z.height >= y.height {
                return branch(branch(a, y.clone(), b)?, z.clone(), b);
            }
            if let Body::Branch(y1, y2) = &y.body {
                return branch(
                    branch(a, y1.clone(), b)?,
                    branch(y2.clone(), z.clone(), b)?,
                    b,
                );
            }
        }
    }
    branch(a, c, b)
}
fn insert(node: &Arc<Node>, key: String, value: ObjectRef, b: &mut Budget) -> Result<Arc<Node>> {
    b.visit()?;
    Ok(match &node.body {
        Body::Leaf(old) => {
            let mut entries = old.clone();
            match entries.binary_search_by(|e| e.0.cmp(&key)) {
                Ok(at) => entries[at].1 = value,
                Err(at) => entries.insert(at, (key, value)),
            }
            if entries.len() <= LEAF {
                leaf(entries, b)?
            } else {
                let right = entries.split_off(entries.len() / 2);
                branch(leaf(entries, b)?, leaf(right, b)?, b)?
            }
        }
        Body::Branch(left, right) => {
            if key < right.min {
                balanced(insert(left, key, value, b)?, right.clone(), b)?
            } else {
                balanced(left.clone(), insert(right, key, value, b)?, b)?
            }
        }
    })
}
impl Node {
    pub(super) fn confirm(&self, reference: ObjectRef) {
        let _ = self.stored.set(reference);
    }
}
/// An in-order walk over an already verified immutable Index. The actual
/// branch height bounds its fixed traversal stack. No row Vec is allocated.
pub(crate) struct IndexEntryWalk<'a> {
    pending: [Option<&'a Node>; 33],
    depth: usize,
    leaf: std::slice::Iter<'a, (String, ObjectRef)>,
}
impl<'a> IndexEntryWalk<'a> {
    pub(crate) fn next(&mut self, b: &mut Budget) -> Result<Option<(&'a str, &'a ObjectRef)>> {
        loop {
            if let Some((key, reference)) = self.leaf.next() {
                return Ok(Some((key.as_str(), reference)));
            }
            let Some(at) = self.depth.checked_sub(1) else {
                return Ok(None);
            };
            self.depth = at;
            let node = self.pending[at]
                .take()
                .ok_or_else(|| invalid("index walk stack slot"))?;
            b.visit()?;
            match &node.body {
                Body::Leaf(values) => self.leaf = values.iter(),
                Body::Branch(left, right) => {
                    require(at + 1 < self.pending.len(), "index walk branch depth")?;
                    self.pending[at] = Some(right.as_ref());
                    self.pending[at + 1] = Some(left.as_ref());
                    self.depth += 2;
                }
            }
        }
    }
}

impl Index {
    pub(crate) fn shares_root_with(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
    /// Compare the writer's path-copy insertion to a separately verified index.
    /// Shared immutable children prove their entire range. A different legal
    /// tree shape is handled by the caller's ordered comparison.
    pub(super) fn matches_insert(
        &self,
        after: &Self,
        key: &str,
        value: &ObjectRef,
        b: &mut Budget,
    ) -> Result<bool> {
        fn equal(a: &Arc<Node>, c: &Arc<Node>, b: &mut Budget) -> Result<bool> {
            b.visit()?;
            b.work((2 * std::mem::size_of::<ObjectRef>() + 64) as u64)?;
            if Arc::ptr_eq(a, c) {
                return Ok(true);
            }
            if let (Some(left), Some(right)) = (a.stored.get(), c.stored.get()) {
                return Ok(left == right);
            }
            match (&a.body, &c.body) {
                (Body::Leaf(left), Body::Leaf(right)) => {
                    if left.len() != right.len() {
                        return Ok(false);
                    }
                    for ((lk, lv), (rk, rv)) in left.iter().zip(right) {
                        b.work(
                            (lk.len() + rk.len() + 2 * std::mem::size_of::<ObjectRef>()) as u64,
                        )?;
                        if lk != rk || lv != rv {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                (Body::Branch(al, ar), Body::Branch(cl, cr)) => {
                    Ok(equal(al, cl, b)? && equal(ar, cr, b)?)
                }
                _ => Ok(false),
            }
        }
        b.stage(key.len() as u64)?;
        b.work(key.len() as u64)?;
        // Inserting an existing key cannot reproduce the already checked +1 count.
        let candidate = self.put(key.to_owned(), value.clone(), b)?;
        let (Some(left), Some(right)) = (&candidate.0, &after.0) else {
            return Ok(false);
        };
        Ok(left.count == right.count && equal(left, right, b)?)
    }
    pub fn len(&self) -> u64 {
        self.0.as_ref().map_or(0, |n| n.count)
    }
    #[cfg_attr(all(test, not(target_arch = "wasm32")), track_caller)]
    pub fn get(&self, key: &str, b: &mut Budget) -> Result<Option<&ObjectRef>> {
        let mut at = self.0.as_ref();
        while let Some(node) = at {
            b.visit()?;
            match &node.body {
                Body::Leaf(e) => {
                    return Ok(e
                        .binary_search_by(|e| e.0.as_str().cmp(key))
                        .ok()
                        .map(|i| &e[i].1));
                }
                Body::Branch(a, c) => at = Some(if key < c.min.as_str() { a } else { c }),
            }
        }
        Ok(None)
    }
    pub fn put(&self, key: String, value: ObjectRef, b: &mut Budget) -> Result<Self> {
        require(!key.is_empty() && key.len() <= 256, "index key")?;
        let next = match &self.0 {
            Some(n) => insert(n, key, value, b)?,
            None => leaf(vec![(key, value)], b)?,
        };
        require(
            next.count <= MAX_COUNT && next.height <= 32,
            "index count/height",
        )?;
        Ok(Self(Some(next)))
    }
    pub fn project(
        &self,
        project: ProjectId,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<IndexRoot> {
        fn walk(
            node: &Arc<Node>,
            project: ProjectId,
            objects: &mut ObjectBatch,
            b: &mut Budget,
        ) -> Result<ObjectRef> {
            b.visit()?;
            if let Some(reference) = node.stored.get() {
                reference.check(project, Role::IndexNode)?;
                return Ok(reference.clone());
            }
            let body = match &node.body {
                Body::Leaf(e) => IndexNode::Leaf { entries: e.clone() },
                Body::Branch(a, c) => IndexNode::Branch {
                    left: walk(a, project, objects, b)?,
                    right: walk(c, project, objects, b)?,
                    split_key: c.min.clone(),
                    min_key: node.min.clone(),
                    max_key: node.max.clone(),
                    count: node.count,
                    height: node.height,
                },
            };
            let reference = objects.put(project, Role::IndexNode, &body, b)?;
            objects
                .index_nodes
                .push((Arc::downgrade(node), reference.clone()));
            Ok(reference)
        }
        Ok(IndexRoot {
            tree: self
                .0
                .as_ref()
                .map(|n| walk(n, project, objects, b))
                .transpose()?,
            count: self.len(),
        })
    }

    pub async fn load<S: AsyncStorage>(
        storage: &S,
        root: &IndexRoot,
        project: ProjectId,
        b: &mut Budget,
    ) -> Result<Self> {
        Self::load_inner(storage, root, project, None, None, b).await
    }
    /// 原load实际校验pass顺手登记完整node/value身份，不再额外遍历树。
    pub(crate) async fn load_collect<S: AsyncStorage>(
        storage: &S,
        root: &IndexRoot,
        project: ProjectId,
        collector: &mut super::closure::RequiredCollector,
        b: &mut Budget,
    ) -> Result<Self> {
        Self::load_inner(storage, root, project, Some(collector), None, b).await
    }
    pub(crate) async fn load_collect_ready<S: AsyncStorage>(
        storage: &S,
        root: &IndexRoot,
        project: ProjectId,
        collector: &mut super::closure::RequiredCollector,
        cache: Option<&mut ReadyIndexCache>,
        b: &mut Budget,
    ) -> Result<Self> {
        Self::load_inner(storage, root, project, Some(collector), cache, b).await
    }
    async fn load_inner<S: AsyncStorage>(
        storage: &S,
        root: &IndexRoot,
        project: ProjectId,
        collector: Option<&mut super::closure::RequiredCollector>,
        cache: Option<&mut ReadyIndexCache>,
        b: &mut Budget,
    ) -> Result<Self> {
        require(root.count <= MAX_COUNT, "index root count")?;
        fn walk<'a, S: AsyncStorage + 'a>(
            storage: &'a S,
            reference: ObjectRef,
            depth: u32,
            project: ProjectId,
            mut collector: Option<&'a mut super::closure::RequiredCollector>,
            mut cache: Option<&'a mut ReadyIndexCache>,
            b: &'a mut Budget,
            seen: &'a mut BTreeSet<BlobId>,
        ) -> Pin<Box<dyn Future<Output = Result<Arc<Node>>> + 'a>> {
            Box::pin(async move {
                require(depth <= 32, "index actual recursion depth")?;
                require(seen.insert(reference.digest), "index repeated child/cycle")?;
                if let Some(cache) = cache.as_deref_mut() {
                    let levels =
                        u64::from(usize::BITS - cache.nodes.len().max(1).leading_zeros()) + 2;
                    b.work(
                        levels
                            * (std::mem::size_of::<BlobId>() + std::mem::size_of::<Arc<Node>>())
                                as u64,
                    )?;
                    if let Some(node) = cache.nodes.get(&reference.digest) {
                        require(
                            node.stored.get() == Some(&reference),
                            "Ready index complete reference identity",
                        )?;
                        if let Some(source) = collector.as_deref()
                            && source.has_source_exact(&reference, b)?
                        {
                            // Every cached descendant was verified under the
                            // original depth/order rules. Disjoint child key
                            // ranges prevent an unchanged subtree recurring
                            // under two paths in the receiving index.
                            require(
                                depth + node.height.saturating_sub(1) <= 32,
                                "Ready cached index depth",
                            )?;
                            cache.used = true;
                            cache.hits = cache.hits.saturating_add(1);
                            return Ok(node.clone());
                        }
                    }
                }
                let body: IndexNode =
                    codec::read(storage, &reference, project, Role::IndexNode, b).await?;
                let node = match body {
                    IndexNode::Leaf { entries } => {
                        require(
                            !entries.is_empty() && entries.len() <= LEAF,
                            "index leaf size",
                        )?;
                        require(
                            entries.iter().all(|e| {
                                !e.0.is_empty() && e.0.len() <= 256 && e.1.project == project
                            }),
                            "index leaf identity",
                        )?;
                        require(
                            entries.windows(2).all(|w| w[0].0 < w[1].0),
                            "index sorted unique keys",
                        )?;
                        if let Some(into) = collector.as_deref_mut() {
                            for (_, value) in &entries {
                                into.record_verified(value, b)?;
                            }
                        }
                        leaf(entries, b)?
                    }
                    IndexNode::Branch {
                        left,
                        right,
                        split_key,
                        min_key,
                        max_key,
                        count,
                        height,
                    } => {
                        let a = walk(
                            storage,
                            left,
                            depth + 1,
                            project,
                            collector.as_deref_mut(),
                            cache.as_deref_mut(),
                            b,
                            seen,
                        )
                        .await?;
                        let c = walk(
                            storage,
                            right,
                            depth + 1,
                            project,
                            collector.as_deref_mut(),
                            cache.as_deref_mut(),
                            b,
                            seen,
                        )
                        .await?;
                        require(
                            a.max < c.min
                                && split_key == c.min
                                && min_key == a.min
                                && max_key == c.max,
                            "index child ranges",
                        )?;
                        require(
                            a.height.abs_diff(c.height) <= 1
                                && height == 1 + a.height.max(c.height)
                                && height <= 32,
                            "index balance/height",
                        )?;
                        require(
                            count
                                == a.count
                                    .checked_add(c.count)
                                    .ok_or_else(|| budget("index count overflow"))?
                                && count <= MAX_COUNT,
                            "index branch count",
                        )?;
                        branch(a, c, b)?
                    }
                };
                if let Some(into) = collector.as_deref_mut() {
                    into.record_verified(&reference, b)?;
                }
                let _ = node.stored.set(reference.clone());
                if let Some(cache) = cache
                    && !cache.nodes.contains_key(&reference.digest)
                {
                    cache.nodes.insert_new(reference.digest, node.clone(), b)?;
                }
                Ok(node)
            })
        }
        let node = match &root.tree {
            None => {
                require(root.count == 0, "empty index count")?;
                None
            }
            Some(reference) => {
                let n = walk(
                    storage,
                    reference.clone(),
                    0,
                    project,
                    collector,
                    cache,
                    b,
                    &mut BTreeSet::new(),
                )
                .await?;
                require(n.count == root.count, "index exact root count")?;
                Some(n)
            }
        };
        Ok(Self(node))
    }
    /// 只收已完整load验证的树。借用遍历全部节点/值，无分页、无重解码，
    /// 不将stored projection的“1个缓存节点”误当完整闭包数量。
    pub(crate) fn collect_verified_refs(
        &self,
        into: &mut super::closure::RequiredCollector,
        b: &mut Budget,
    ) -> Result<()> {
        fn walk(
            node: &Node,
            into: &mut super::closure::RequiredCollector,
            b: &mut Budget,
        ) -> Result<()> {
            b.visit()?;
            b.work(std::mem::size_of::<Node>() as u64)?;
            let reference = node
                .stored
                .get()
                .ok_or_else(|| invalid("closure requires verified loaded Index node"))?;
            into.record_verified(reference, b)?;
            match &node.body {
                Body::Leaf(values) => {
                    for (_, value) in values {
                        into.record_verified(value, b)?;
                    }
                }
                Body::Branch(left, right) => {
                    walk(left, into, b)?;
                    walk(right, into, b)?;
                }
            }
            Ok(())
        }
        if let Some(root) = &self.0 {
            walk(root, into, b)?;
        }
        Ok(())
    }
    pub(crate) fn entry_walk(&self) -> IndexEntryWalk<'_> {
        let mut pending = [None; 33];
        pending[0] = self.0.as_deref();
        IndexEntryWalk {
            pending,
            depth: usize::from(self.0.is_some()),
            leaf: [].iter(),
        }
    }
    /// Explicit cold closure enumeration, never used by per-edit projection.
    pub fn entries<'a>(&'a self, b: &mut Budget) -> Result<Vec<(&'a str, &'a ObjectRef)>> {
        fn walk<'a>(
            n: &'a Node,
            out: &mut Vec<(&'a str, &'a ObjectRef)>,
            b: &mut Budget,
        ) -> Result<()> {
            b.visit()?;
            match &n.body {
                Body::Leaf(e) => out.extend(e.iter().map(|e| (e.0.as_str(), &e.1))),
                Body::Branch(a, c) => {
                    walk(a, out, b)?;
                    walk(c, out, b)?;
                }
            }
            Ok(())
        }
        b.stage(
            self.len()
                .checked_mul(32)
                .ok_or_else(|| budget("index enumeration"))?,
        )?;
        let mut out = Vec::new();
        if let Some(n) = &self.0 {
            walk(n, &mut out, b)?;
        }
        Ok(out)
    }
}

