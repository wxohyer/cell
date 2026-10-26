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
const MAX_COUNT: u64 = 262_144;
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
enum Body {
    Leaf(Vec<(String, ObjectRef)>),
    Branch(Arc<Node>, Arc<Node>),
}
fn leaf(entries: Vec<(String, ObjectRef)>) -> Arc<Node> {
    debug_assert!(!entries.is_empty() && entries.len() <= LEAF);
    Arc::new(Node {
        min: entries[0].0.clone(),
        max: entries[entries.len() - 1].0.clone(),
        count: entries.len() as u64,
        logical_bytes: entries.iter().map(|(_, value)| value.length as u128).sum(),
        height: 1,
        body: Body::Leaf(entries),
        stored: OnceLock::new(),
    })
}
fn branch(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
    Arc::new(Node {
        min: a.min.clone(),
        max: b.max.clone(),
        count: a.count + b.count,
        logical_bytes: a.logical_bytes + b.logical_bytes,
        height: 1 + a.height.max(b.height),
        body: Body::Branch(a, b),
        stored: OnceLock::new(),
    })
}
fn balanced(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
    if a.height > b.height + 1 {
        if let Body::Branch(x, y) = &a.body {
            if x.height >= y.height {
                return branch(x.clone(), branch(y.clone(), b));
            }
            if let Body::Branch(y1, y2) = &y.body {
                return branch(branch(x.clone(), y1.clone()), branch(y2.clone(), b));
            }
        }
    } else if b.height > a.height + 1 {
        if let Body::Branch(y, z) = &b.body {
            if z.height >= y.height {
                return branch(branch(a, y.clone()), z.clone());
            }
            if let Body::Branch(y1, y2) = &y.body {
                return branch(branch(a, y1.clone()), branch(y2.clone(), z.clone()));
            }
        }
    }
    branch(a, b)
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
                leaf(entries)
            } else {
                let right = entries.split_off(entries.len() / 2);
                branch(leaf(entries), leaf(right))
            }
        }
        Body::Branch(left, right) => {
            if key < right.min {
                balanced(insert(left, key, value, b)?, right.clone())
            } else {
                balanced(left.clone(), insert(right, key, value, b)?)
            }
        }
    })
}
fn remove(node: &Arc<Node>, key: &str, b: &mut Budget) -> Result<Option<Arc<Node>>> {
    b.visit()?;
    Ok(match &node.body {
        Body::Leaf(old) => {
            let Ok(at) = old.binary_search_by(|e| e.0.as_str().cmp(key)) else {
                return Ok(Some(node.clone()));
            };
            let mut entries = old.clone();
            entries.remove(at);
            if entries.is_empty() {
                None
            } else {
                Some(leaf(entries))
            }
        }
        Body::Branch(a, c) => {
            if key < c.min.as_str() {
                match remove(a, key, b)? {
                    None => Some(c.clone()),
                    Some(x) => Some(balanced(x, c.clone())),
                }
            } else {
                match remove(c, key, b)? {
                    None => Some(a.clone()),
                    Some(x) => Some(balanced(a.clone(), x)),
                }
            }
        }
    })
}
impl Node {
    pub(super) fn confirm(&self, reference: ObjectRef) {
        let _ = self.stored.set(reference);
    }
}
impl Index {
    pub(crate) fn logical_bytes(&self) -> u128 {
        self.0.as_ref().map_or(0, |node| node.logical_bytes)
    }
    pub fn len(&self) -> u64 {
        self.0.as_ref().map_or(0, |n| n.count)
    }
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
            None => leaf(vec![(key, value)]),
        };
        require(
            next.count <= MAX_COUNT && next.height <= 32,
            "index count/height",
        )?;
        Ok(Self(Some(next)))
    }
    pub fn remove(&self, key: &str, b: &mut Budget) -> Result<Self> {
        Ok(Self(match &self.0 {
            None => None,
            Some(n) => remove(n, key, b)?,
        }))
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
    /// Bounded path witness; it does not enumerate or attest sibling subtrees.
    pub(crate) fn membership(
        &self,
        key: &str,
        project: ProjectId,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<IndexMembership> {
        self.project(project, objects, b)?;
        let value = self
            .get(key, b)?
            .ok_or_else(|| invalid("membership key missing"))?
            .clone();
        let mut path = Vec::new();
        let mut at = self
            .0
            .as_ref()
            .ok_or_else(|| invalid("membership empty index"))?;
        loop {
            require(path.len() < 32, "membership depth")?;
            b.visit()?;
            // project has either a confirmed cache ref or this batch's exact
            // bytes. Re-projecting one path never traverses confirmed siblings.
            let one = Self(Some(at.clone())).project(project, objects, b)?;
            path.push(one.tree.ok_or_else(|| invalid("membership node"))?);
            match &at.body {
                Body::Leaf(_) => break,
                Body::Branch(left, right) => {
                    at = if key < right.min.as_str() {
                        left
                    } else {
                        right
                    }
                }
            }
        }
        Ok(IndexMembership {
            key: key.into(),
            value,
            path,
        })
    }
    pub async fn load<S: AsyncStorage>(
        storage: &S,
        root: &IndexRoot,
        project: ProjectId,
        b: &mut Budget,
    ) -> Result<Self> {
        require(root.count <= MAX_COUNT, "index root count")?;
        fn walk<'a, S: AsyncStorage + 'a>(
            storage: &'a S,
            reference: ObjectRef,
            depth: u32,
            project: ProjectId,
            b: &'a mut Budget,
            seen: &'a mut BTreeSet<BlobId>,
        ) -> Pin<Box<dyn Future<Output = Result<Arc<Node>>> + 'a>> {
            Box::pin(async move {
                require(depth <= 32, "index actual recursion depth")?;
                require(seen.insert(reference.digest), "index repeated child/cycle")?;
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
                        leaf(entries)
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
                        let a = walk(storage, left, depth + 1, project, b, seen).await?;
                        let c = walk(storage, right, depth + 1, project, b, seen).await?;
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
                        branch(a, c)
                    }
                };
                let _ = node.stored.set(reference);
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
