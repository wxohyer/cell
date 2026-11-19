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
    projection: IndexProjectionBounds,
    retained_bytes: u64,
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
    pub(crate) fn hits(&self) -> u64 {
        self.hits
    }
}

enum Body {
    Leaf(Vec<(String, ObjectRef)>),
    Branch(Arc<Node>, Arc<Node>),
}
/// 仅 Index::project 的对象引用数、编码字节与节点访问上界。
/// 不含 StateRoot/WalFrame、codec 多遍 work、临时 clone 或 publication 费用。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct IndexProjectionBounds {
    pub(crate) object_refs: u64,
    pub(crate) encoded_bytes: u64,
    pub(crate) node_visits: u64,
}
fn bound_add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| budget("index bound addition overflow"))
}
fn bound_mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b)
        .ok_or_else(|| budget("index bound multiplication overflow"))
}
fn bound_usize(value: usize) -> Result<u64> {
    u64::try_from(value).map_err(|_| budget("index bound usize overflow"))
}
fn bound_sum(values: impl IntoIterator<Item = u64>) -> Result<u64> {
    values.into_iter().try_fold(0, bound_add)
}

// 闭合 JSON 长度计数，不分配编码 buffer，不构造或 hash 占位 ObjectRef。
// ProjectId 使用 typed.rs 的 PREFIX:hyphenated-UUID；BlobId 使用 blob:64hex。
// 两者当前都是 ASCII。数字按完整 u32/u64 宽度，覆盖 put 尚未校验的 ref。
const PROJECT_JSON_BYTES: u64 = 2 + "project:".len() as u64 + 36;
const BLOB_JSON_BYTES: u64 = 2 + "blob:".len() as u64 + 64;
const U32_JSON_BYTES: u64 = 10;
const U64_JSON_BYTES: u64 = 20;
fn role_json_bytes(role: Role) -> u64 {
    let name = match role {
        Role::RawBody => "raw_body",
        Role::Catalog => "catalog",
        Role::Settings => "settings",
        Role::Folders => "folders",
        Role::ResourceArchive => "resource_archive",
        Role::PublishedCommit => "published_commit",
        Role::Image => "image",
        Role::IndexNode => "index_node",
        Role::AuthorOwner => "author_owner",
        Role::SavedOwner => "saved_owner",
        Role::HistoryEntry => "history_entry",
        Role::Effect => "effect",
        Role::Delta => "delta",
        Role::Diff => "diff",
        Role::Request => "request",
        Role::ImportProof => "import_proof",
        Role::HistoryNode => "history_node",
        Role::HistoryRoot => "history_root",
        Role::TerminalResult => "terminal_result",
        Role::StateRoot => "state_root",
        Role::WalFrame => "wal_frame",
        Role::Checkpoint => "checkpoint",
        Role::PublicationPlan => "publication_plan",
    };
    name.len() as u64 + 2
}
fn json_string_bytes(value: &str) -> Result<u64> {
    value.as_bytes().iter().try_fold(2, |sum, byte| {
        // serde_json 的默认 UTF-8 writer：引号/反斜线与短控制转义占2字节，
        // 其余 ASCII 控制字符为 \u00xx；非 ASCII 原字节保留。
        let bytes = match *byte {
            b'"' | b'\\' | b'\x08' | b'\t' | b'\n' | b'\x0c' | b'\r' => 2,
            0..=0x1f => 6,
            _ => 1,
        };
        bound_add(sum, bytes)
    })
}
fn ref_json_upper(role: Role) -> Result<u64> {
    bound_sum([
        r#"{"role":"#.len() as u64,
        role_json_bytes(role),
        r#","version":"#.len() as u64,
        U32_JSON_BYTES,
        r#","project":"#.len() as u64,
        PROJECT_JSON_BYTES,
        r#","digest":"#.len() as u64,
        BLOB_JSON_BYTES,
        r#","length":"#.len() as u64,
        U64_JSON_BYTES,
        1,
    ])
}
fn actual_ref_json_upper(value: &ObjectRef) -> Result<u64> {
    // 新增字段时必须同步审查计数公式；角色和数值均无需在此改变合法性规则。
    let ObjectRef {
        role,
        version: _,
        project: _,
        digest: _,
        length: _,
    } = value;
    ref_json_upper(*role)
}
fn envelope_json_upper(payload: u64) -> Result<u64> {
    bound_sum([
        r#"{"role":"#.len() as u64,
        role_json_bytes(Role::IndexNode),
        r#","version":"#.len() as u64,
        U32_JSON_BYTES,
        r#","project":"#.len() as u64,
        PROJECT_JSON_BYTES,
        r#","payload":"#.len() as u64,
        payload,
        1,
    ])
}
fn own_projection_bytes(node: &Node) -> Result<u64> {
    let payload = match &node.body {
        Body::Leaf(entries) => {
            let mut bytes = r#"{"kind":"leaf","entries":["#.len() as u64;
            for (at, (key, value)) in entries.iter().enumerate() {
                bytes = bound_sum([
                    bytes,
                    u64::from(at > 0),
                    3, // [key,reference] 的两个括号和逗号。
                    json_string_bytes(key)?,
                    actual_ref_json_upper(value)?,
                ])?;
            }
            bound_add(bytes, "]}".len() as u64)?
        }
        Body::Branch(_, right) => bound_sum([
            r#"{"kind":"branch","left":"#.len() as u64,
            ref_json_upper(Role::IndexNode)?,
            r#","right":"#.len() as u64,
            ref_json_upper(Role::IndexNode)?,
            r#","split_key":"#.len() as u64,
            json_string_bytes(&right.min)?,
            r#","min_key":"#.len() as u64,
            json_string_bytes(&node.min)?,
            r#","max_key":"#.len() as u64,
            json_string_bytes(&node.max)?,
            r#","count":"#.len() as u64,
            U64_JSON_BYTES,
            r#","height":"#.len() as u64,
            U32_JSON_BYTES,
            1,
        ])?,
    };
    envelope_json_upper(payload)
}

// 与既有 retained_reservation 相同的保守 allocation policy：4个usize的
// slack、Arc双atomic控制块及对齐。不是 allocator usable-size、peak 或 RSS。
// Node inline 已包含 Vec/String/子Arc/OnceLock/摘要字段；下面只加其堆分配。
const _: () = assert!(!std::mem::needs_drop::<ObjectRef>());
fn allocation_slack() -> Result<u64> {
    bound_mul(4, std::mem::size_of::<usize>() as u64)
}
fn string_retained_bytes(value: &String) -> Result<u64> {
    if value.capacity() == 0 {
        Ok(0)
    } else {
        bound_add(bound_usize(value.capacity())?, allocation_slack()?)
    }
}
fn own_retained_bytes(node: &Node) -> Result<u64> {
    let mut bytes = bound_sum([
        std::mem::size_of::<Node>() as u64,
        2 * std::mem::size_of::<std::sync::atomic::AtomicUsize>() as u64,
        (std::mem::align_of::<Node>() - 1) as u64,
        allocation_slack()?,
        string_retained_bytes(&node.min)?,
        string_retained_bytes(&node.max)?,
    ])?;
    match &node.body {
        Body::Leaf(entries) => {
            bytes = bound_add(
                bytes,
                bound_mul(
                    bound_usize(entries.capacity())?,
                    std::mem::size_of::<(String, ObjectRef)>() as u64,
                )?,
            )?;
            if entries.capacity() > 0 {
                bytes = bound_add(bytes, allocation_slack()?)?;
            }
            for (key, _) in entries {
                bytes = bound_add(bytes, string_retained_bytes(key)?)?;
            }
        }
        Body::Branch(left, right) => {
            bytes = bound_sum([bytes, left.retained_bytes, right.retained_bytes])?;
        }
    }
    Ok(bytes)
}
fn finish_node(mut node: Node, b: &mut Budget) -> Result<Arc<Node>> {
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
    b.work(bound_add(
        key_bytes,
        std::mem::size_of::<IndexProjectionBounds>() as u64,
    )?)?;
    let mut projection = IndexProjectionBounds {
        object_refs: 1,
        encoded_bytes: own_projection_bytes(&node)?,
        node_visits: 1,
    };
    if let Body::Branch(left, right) = &node.body {
        for child in [left, right] {
            let child = child.projection_bounds();
            projection.object_refs = bound_add(projection.object_refs, child.object_refs)?;
            projection.encoded_bytes = bound_add(projection.encoded_bytes, child.encoded_bytes)?;
            projection.node_visits = bound_add(projection.node_visits, child.node_visits)?;
        }
    }
    node.projection = projection;
    node.retained_bytes = own_retained_bytes(&node)?;
    // 保证 O(1) 的root查询能加上Index handle，不把checked失败延迟到接受之后。
    bound_add(node.retained_bytes, std::mem::size_of::<Index>() as u64)?;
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
            projection: IndexProjectionBounds::default(),
            retained_bytes: 0,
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
            projection: IndexProjectionBounds::default(),
            retained_bytes: 0,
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
                Some(leaf(entries, b)?)
            }
        }
        Body::Branch(a, c) => {
            if key < c.min.as_str() {
                match remove(a, key, b)? {
                    None => Some(c.clone()),
                    Some(x) => Some(balanced(x, c.clone(), b)?),
                }
            } else {
                match remove(c, key, b)? {
                    None => Some(a.clone()),
                    Some(x) => Some(balanced(a.clone(), x, b)?),
                }
            }
        }
    })
}
impl Node {
    fn projection_bounds(&self) -> IndexProjectionBounds {
        if self.stored.get().is_some() {
            // walk在缓存命中前仍调用visit。持久确认不减少root强持有量。
            IndexProjectionBounds {
                node_visits: 1,
                ..Default::default()
            }
        } else {
            // 子树稍后确认时，本摘要只会多计；无需反向修改共享祖先。
            self.projection
        }
    }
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
    /// 原索引的逐节点投影。只持不可变根；每次step最多编码一个闭合IndexNode。
    pub(crate) fn projection_stepper(&self, b: &mut Budget) -> Result<IndexProjectionStepper> {
        let retained = IndexProjectionStepper::retained_upper()?;
        b.stage(retained)?;
        b.work(retained)?;
        let mut stack = Vec::with_capacity(65);
        if let Some(root) = &self.0 {
            stack.push(IndexProjectionVisit::Enter(root.clone()));
        }
        Ok(IndexProjectionStepper {
            stack,
            values: Vec::with_capacity(33),
            count: self.len(),
            completed: None,
        })
    }
    pub(crate) fn projection_bounds(&self) -> IndexProjectionBounds {
        self.0
            .as_ref()
            .map_or_else(IndexProjectionBounds::default, |node| {
                node.projection_bounds()
            })
    }
    /// 包含当前handle和全部reachable节点；跨票据共享可保守重复计费。
    /// 只计已持有结构，不含project临时clone/编码输出或进程RSS。
    pub(crate) fn retained_root_bytes(&self) -> u64 {
        self.0
            .as_ref()
            .map_or(0, |node| node.retained_bytes)
            .checked_add(std::mem::size_of::<Self>() as u64)
            .expect("root handle overflow checked during node construction")
    }
    pub(crate) fn logical_bytes(&self) -> u128 {
        self.0.as_ref().map_or(0, |node| node.logical_bytes)
    }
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
    /// 完整小 owner 表共用一个实际 leaf 来源，避免每行重新投影、查找同一根。
    /// 输出仍是原 membership wire；接收方照常验证实际 leaf 全集和每个端点。
    pub(crate) fn complete_leaf_memberships(
        &self,
        project: ProjectId,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<Vec<IndexMembership>> {
        let Some(node) = &self.0 else {
            return Ok(Vec::new());
        };
        let Body::Leaf(entries) = &node.body else {
            return Err(invalid("complete owner membership requires canonical leaf"));
        };
        require(
            entries.len() <= MAX_ACTIVE_AUTHORS,
            "complete owner membership bound",
        )?;
        let root = self
            .project(project, objects, b)?
            .tree
            .ok_or_else(|| invalid("complete owner membership root missing"))?;
        let retained = entries.iter().try_fold(
            std::mem::size_of::<Vec<IndexMembership>>() as u64,
            |total, (key, _)| {
                total
                    .checked_add(
                        (std::mem::size_of::<IndexMembership>()
                            + std::mem::size_of::<ObjectRef>()
                            + key.len()) as u64,
                    )
                    .ok_or_else(|| budget("complete owner membership allocation"))
            },
        )?;
        b.work(retained)?;
        b.stage(retained)?;
        b.resident(retained)?;
        Ok(entries
            .iter()
            .map(|(key, value)| IndexMembership {
                key: key.clone(),
                value: value.clone(),
                path: vec![root.clone()],
            })
            .collect())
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

#[derive(Clone)]
enum IndexProjectionVisit {
    Enter(Arc<Node>),
    Leave(Arc<Node>),
}
pub(crate) struct IndexProjectionStepper {
    stack: Vec<IndexProjectionVisit>,
    values: Vec<ObjectRef>,
    count: u64,
    completed: Option<IndexRoot>,
}
impl IndexProjectionStepper {
    pub(crate) fn retained_upper() -> Result<u64> {
        bound_sum([
            std::mem::size_of::<Self>() as u64,
            bound_mul(65, std::mem::size_of::<IndexProjectionVisit>() as u64)?,
            bound_mul(33, std::mem::size_of::<ObjectRef>() as u64)?,
            bound_mul(2, allocation_slack()?)?,
        ])
    }
    pub(crate) fn step(
        &mut self,
        project: ProjectId,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<ProjectionStep> {
        if self.completed.is_some() {
            return Ok(ProjectionStep::Ready);
        }
        let Some(visit) = self.stack.last().cloned() else {
            require(
                self.values.len() == usize::from(self.count > 0),
                "index stepper result arity",
            )?;
            self.completed = Some(IndexRoot {
                tree: self.values.pop(),
                count: self.count,
            });
            return Ok(ProjectionStep::Ready);
        };
        match visit {
            IndexProjectionVisit::Enter(node) => {
                b.visit()?;
                if let Some(reference) = node.stored.get() {
                    reference.check(project, Role::IndexNode)?;
                    self.stack.pop();
                    self.values.push(reference.clone());
                } else {
                    match &node.body {
                        Body::Leaf(entries) => {
                            let reference = objects.put(
                                project,
                                Role::IndexNode,
                                &IndexNode::Leaf {
                                    entries: entries.clone(),
                                },
                                b,
                            )?;
                            objects
                                .index_nodes
                                .push((Arc::downgrade(&node), reference.clone()));
                            self.stack.pop();
                            self.values.push(reference);
                        }
                        Body::Branch(left, right) => {
                            require(self.stack.len() + 2 <= 65, "index stepper stack bound")?;
                            self.stack.pop();
                            self.stack.push(IndexProjectionVisit::Leave(node.clone()));
                            self.stack.push(IndexProjectionVisit::Enter(right.clone()));
                            self.stack.push(IndexProjectionVisit::Enter(left.clone()));
                        }
                    }
                }
            }
            IndexProjectionVisit::Leave(node) => {
                let Body::Branch(_, right_node) = &node.body else {
                    return Err(invalid("index leave is not branch"));
                };
                require(self.values.len() >= 2, "index stepper child pair")?;
                let count = self.values.len();
                let right = self.values[count - 1].clone();
                let left = self.values[count - 2].clone();
                let body = IndexNode::Branch {
                    left,
                    right,
                    split_key: right_node.min.clone(),
                    min_key: node.min.clone(),
                    max_key: node.max.clone(),
                    count: node.count,
                    height: node.height,
                };
                let reference = objects.put(project, Role::IndexNode, &body, b)?;
                objects
                    .index_nodes
                    .push((Arc::downgrade(&node), reference.clone()));
                self.stack.pop();
                self.values.truncate(count - 2);
                self.values.push(reference);
            }
        }
        require(self.values.len() <= 33, "index stepper values bound")?;
        Ok(ProjectionStep::More)
    }
    pub(crate) fn result(&self) -> Result<IndexRoot> {
        self.completed
            .clone()
            .ok_or_else(|| invalid("index projection not ready"))
    }
}

#[cfg(test)]
#[path = "index_bounds_tests.rs"]
mod index_bounds_tests;
