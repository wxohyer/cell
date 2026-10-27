//! 接受前的 owned 历史投影。只持有节点 lease，不提前收集整棵树。
//! pending seed 来自原 Runtime 已接受的 batch；提案自身只写 local memo。
use super::*;
use db::operation_history::HistoryNodeLease;

const CACHE_LIMIT: usize = 16_384;
const STACK_LIMIT: usize = 65;
const VALUE_LIMIT: usize = 34;
// 包括 HashMap 桶余量、weak/Arc 控制、ObjectBatch 注册及至多两个 ledger edge。
// 这是保守的受控 metadata 模型，不是 allocator/RSS 声明。
const NODE_METADATA: u64 = 4096;

#[derive(Clone)]
enum Visit {
    Enter(HistoryNodeLease<ProjectChangeSet>),
    Leave(HistoryNodeLease<ProjectChangeSet>),
}
struct Memo {
    reference: ObjectRef,
    // pending bytes 必须随原引用保活，不能把一个尚未落盘的 ref 当耐久证明。
    payload: Arc<[u8]>,
    // Some 仅来自本 task/其原 ObjectBatch；trim 后必须逐节点重放可达闭包。
    // None 是原已接受 pending，原 Runtime/flush 继续保护整个子树。
    body: Option<HistoryNode>,
}
pub(crate) struct HistoryProjectionStepper {
    projection: HistoryProjection,
    pending: PendingReservations,
    rows: Option<Vec<WalReservation>>,
    pending_row: usize,
    pending_at: usize,
    local_at: usize,
    local_end: Option<usize>,
    memo: HashMap<WeakHistoryNode<ProjectChangeSet>, Memo>,
    stack: Vec<Visit>,
    values: Vec<ObjectRef>,
    root: HistoryRoot,
    completed: Option<ObjectRef>,
    #[cfg(test)]
    visited: u64,
    #[cfg(test)]
    encoded: u64,
}
impl HistoryProjection {
    /// O(1) 捕获根和原 pending 队列；不复制 Runtime.pending 容器。
    /// 队列只含原 Runtime 已接受的事实，不可传入未接受提案伪装 pending。
    pub(crate) fn stepper(
        &self,
        history: &OperationHistory<ProjectChangeSet>,
        project: db::ProjectId,
        publication_context: ObjectRef,
        pending: PendingReservations,
        b: &mut Budget,
    ) -> Result<HistoryProjectionStepper> {
        publication_context.check(project, Role::PublishedCommit)?;
        require(
            history
                .undo_len()
                .checked_add(history.redo_len())
                .is_some_and(|n| n <= HISTORY_COUNT as usize),
            "combined history count",
        )?;
        let (undo, redo) = history.root_views();
        let charged = undo
            .map_or(0, |n| n.charge())
            .checked_add(redo.map_or(0, |n| n.charge()))
            .ok_or_else(|| budget("combined history charge overflow"))?;
        require(charged <= HISTORY_BYTES as u128, "combined history charge")?;
        require(
            undo.into_iter().chain(redo).all(|n| n.height() <= 32),
            "history projection height",
        )?;
        let fixed = HistoryProjectionStepper::retained_upper()?;
        b.work(fixed)?;
        b.stage(fixed)?;
        b.resident(fixed)?;
        let mut stack = Vec::with_capacity(STACK_LIMIT);
        // LIFO 保持 wire 中的 undo、redo 及左右子树原顺序。
        if let Some(node) = redo {
            stack.push(Visit::Enter(node.lease()));
        }
        if let Some(node) = undo {
            stack.push(Visit::Enter(node.lease()));
        }
        Ok(HistoryProjectionStepper {
            projection: self.clone(),
            pending,
            rows: None,
            pending_row: 0,
            pending_at: 0,
            local_at: 0,
            local_end: None,
            memo: HashMap::new(),
            stack,
            values: Vec::with_capacity(VALUE_LIMIT),
            root: HistoryRoot {
                undo: None,
                redo: None,
                undo_count: history.undo_len() as u64,
                redo_count: history.redo_len() as u64,
                charged_bytes: charged as u64,
                publication_context,
            },
            completed: None,
            #[cfg(test)]
            visited: 0,
            #[cfg(test)]
            encoded: 0,
        })
    }
}
impl HistoryProjectionStepper {
    /// 固定 continuation 元数据；memo 每个实际节点另外先收 NODE_METADATA。
    /// 外部 owning roots、pending 队列可达事实和编码 payload 由调用方/原 batch 计费。
    pub(crate) fn retained_upper() -> Result<u64> {
        Ok((std::mem::size_of::<Self>()
            + STACK_LIMIT * std::mem::size_of::<Visit>()
            + VALUE_LIMIT * std::mem::size_of::<ObjectRef>()
            + 256 * std::mem::size_of::<WalReservation>()
            + 8 * std::mem::size_of::<usize>()) as u64)
    }
    fn seed(&mut self, source: &ObjectBatch, at: usize, local: bool, b: &mut Budget) -> Result<()> {
        let (cache, key, reference) = &source.history_nodes[at];
        b.visit()?;
        b.work(std::mem::size_of_val(&source.history_nodes[at]) as u64)?;
        if !Arc::ptr_eq(cache, &self.projection.nodes)
            || !key.is_alive()
            || self.memo.contains_key(key)
        {
            return Ok(());
        }
        {
            let durable = self
                .projection
                .nodes
                .lock()
                .map_err(|_| invalid("history projection cache poisoned"))?;
            if durable.contains_key(key) {
                return Ok(());
            }
        }
        let project = self.root.publication_context.project;
        reference.check(project, Role::HistoryNode)?;
        require(
            source.refs.get(&(Role::HistoryNode, reference.digest)) == Some(reference),
            "pending history typed reference proof",
        )?;
        let bytes = source
            .objects
            .get(&reference.digest)
            .ok_or_else(|| invalid("pending history payload missing"))?;
        require(
            bytes.len() as u64 == reference.length,
            "pending history payload length",
        )?;
        b.work(bytes.len() as u64)?;
        require(
            db::BlobId::for_bytes(bytes) == reference.digest,
            "pending history payload digest",
        )?;
        self.admit_memo()?;
        b.work(NODE_METADATA)?;
        b.stage(NODE_METADATA)?;
        b.resident(
            NODE_METADATA
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| budget("history memo retained overflow"))?,
        )?;
        let body = if local {
            let envelope: Envelope<HistoryNode> = decode(bytes, Role::HistoryNode, b)?;
            require(
                envelope.project == project
                    && envelope.role == Role::HistoryNode
                    && envelope.version == VERSION,
                "local history envelope identity",
            )?;
            Some(envelope.payload)
        } else {
            None
        };
        self.memo.insert(
            key.clone(),
            Memo {
                reference: reference.clone(),
                payload: bytes.clone(),
                body,
            },
        );
        Ok(())
    }
    /// 一步最多处理一个 seed/树节点；所有 fallible 工作先于游标、栈和memo推进。
    /// 调用方在 More、失败和 trim 后继续使用同一个原 job Budget。
    pub(crate) fn step(
        &mut self,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<ProjectionStep> {
        if self.completed.is_some() {
            return Ok(ProjectionStep::Ready);
        }
        b.phase(VisitPhase::HistoryProjection);
        if self.rows.is_none() {
            // 原队列最多256条票据。只克隆各条Arc句柄，下一步才枚举单个node。
            self.rows = Some(self.pending.ordered(b)?);
            return Ok(ProjectionStep::More);
        }
        let rows = self.rows.as_ref().expect("ordered history pending queue");
        if let Some(row) = rows.get(self.pending_row) {
            let pending = row.objects().clone();
            if self.pending_at < pending.history_nodes.len() {
                self.seed(&pending, self.pending_at, false, b)?;
                self.pending_at += 1;
            } else {
                self.pending_row += 1;
                self.pending_at = 0;
            }
            return Ok(ProjectionStep::More);
        }
        let end = *self.local_end.get_or_insert(objects.history_nodes.len());
        if self.local_at < end {
            self.seed(objects, self.local_at, true, b)?;
            self.local_at += 1;
            return Ok(ProjectionStep::More);
        }
        let project = self.root.publication_context.project;
        let Some(visit) = self.stack.last().cloned() else {
            let expected =
                usize::from(self.root.undo_count > 0) + usize::from(self.root.redo_count > 0);
            require(
                self.values.len() == expected,
                "history stepper result arity",
            )?;
            b.work(NODE_METADATA)?;
            b.stage(NODE_METADATA)?;
            let mut root = self.root.clone();
            let mut at = 0;
            if root.undo_count > 0 {
                root.undo = Some(self.values[at].clone());
                at += 1;
            }
            if root.redo_count > 0 {
                root.redo = Some(self.values[at].clone());
            }
            let reference = objects.put(project, Role::HistoryRoot, &root, b)?;
            objects.ledger_history_root(&reference, &root);
            self.completed = Some(reference);
            self.root = root;
            return Ok(ProjectionStep::Ready);
        };
        match visit {
            Visit::Enter(node) => {
                require(
                    self.values.len() < VALUE_LIMIT,
                    "history stepper values bound",
                )?;
                b.visit()?;
                let key = node.weak_key();
                let durable = {
                    let nodes = self
                        .projection
                        .nodes
                        .lock()
                        .map_err(|_| invalid("history projection cache poisoned"))?;
                    require(
                        nodes.len() <= CACHE_LIMIT,
                        "history durable cache full / NeedsCold",
                    )?;
                    nodes.get(&key).cloned()
                };
                if let Some(reference) = durable {
                    reference.check(project, Role::HistoryNode)?;
                    self.stack.pop();
                    self.values.push(reference);
                } else if let Some(memo) = self.memo.get(&key).filter(|memo| memo.body.is_none()) {
                    memo.reference.check(project, Role::HistoryNode)?;
                    // 复制当前命中的原 bytes 句柄；原 pending snapshot 保护整个子树，
                    // ACK 后只有 persist 的 durable 确认才能替代这份保护。
                    b.work(NODE_METADATA)?;
                    b.stage(NODE_METADATA)?;
                    objects
                        .objects
                        .entry(memo.reference.digest)
                        .or_insert_with(|| memo.payload.clone());
                    objects.refs.insert(
                        (Role::HistoryNode, memo.reference.digest),
                        memo.reference.clone(),
                    );
                    self.stack.pop();
                    self.values.push(memo.reference.clone());
                } else {
                    match node.parts() {
                        HistoryNodeParts::Leaf { operation, .. } => {
                            let entry = operation
                                .reference_entry()
                                .ok_or_else(|| invalid("unproven/mixed history entry"))?;
                            entry.reference.check(project, Role::HistoryEntry)?;
                            let body = HistoryNode::Leaf {
                                entry: entry.reference.clone(),
                            };
                            let reference = self.encode_node(&node, &body, objects, b)?;
                            self.stack.pop();
                            self.values.push(reference);
                        }
                        HistoryNodeParts::Branch { left, right } => {
                            require(
                                self.stack.len() + 2 <= STACK_LIMIT,
                                "history stepper stack bound",
                            )?;
                            b.work((3 * std::mem::size_of::<Visit>()) as u64)?;
                            let left = left.lease();
                            let right = right.lease();
                            self.stack.pop();
                            self.stack.push(Visit::Leave(node));
                            self.stack.push(Visit::Enter(right));
                            self.stack.push(Visit::Enter(left));
                        }
                    }
                }
                #[cfg(test)]
                {
                    self.visited += 1;
                }
            }
            Visit::Leave(node) => {
                require(self.values.len() >= 2, "history stepper child pair")?;
                let count = self.values.len();
                let body = HistoryNode::Branch {
                    left: self.values[count - 2].clone(),
                    right: self.values[count - 1].clone(),
                    count: u64::try_from(node.count()).map_err(|_| budget("history count"))?,
                    charge: u64::try_from(node.charge()).map_err(|_| budget("history charge"))?,
                    height: node.height(),
                };
                let reference = self.encode_node(&node, &body, objects, b)?;
                self.stack.pop();
                self.values.truncate(count - 2);
                self.values.push(reference);
            }
        }
        Ok(ProjectionStep::More)
    }
    fn encode_node(
        &mut self,
        node: &HistoryNodeLease<ProjectChangeSet>,
        body: &HistoryNode,
        objects: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<ObjectRef> {
        let key = node.weak_key();
        if let Some(memo) = self.memo.get(&key) {
            require(memo.body.is_some(), "local history replay source")?;
            memo.reference
                .check(self.root.publication_context.project, Role::HistoryNode)?;
            b.work(NODE_METADATA)?;
            b.stage(NODE_METADATA)?;
            // 子树已在前面的 Enter/Leave 分步重放，包含所有需要持久的真实bytes。
            objects
                .objects
                .entry(memo.reference.digest)
                .or_insert_with(|| memo.payload.clone());
            objects.refs.insert(
                (Role::HistoryNode, memo.reference.digest),
                memo.reference.clone(),
            );
            objects.ledger_history_node(&memo.reference, body);
            objects.history_nodes.push((
                self.projection.nodes.clone(),
                key,
                memo.reference.clone(),
            ));
            return Ok(memo.reference.clone());
        }
        self.admit_memo()?;
        b.work(NODE_METADATA)?;
        b.stage(NODE_METADATA)?;
        b.resident(NODE_METADATA)?;
        let mut staged = ObjectBatch::default();
        let reference = staged.put(
            self.root.publication_context.project,
            Role::HistoryNode,
            body,
            b,
        )?;
        b.resident(reference.length)?;
        // 原bytes编码与memo驻留额度都成功后才把单节点加入输出batch。
        objects.merge(staged, b)?;
        objects.ledger_history_node(&reference, body);
        // ObjectBatch::put 已建立实际 bytes；之后只有无失败的注册，不发布 durable map。
        let payload = objects.objects[&reference.digest].clone();
        self.memo.insert(
            key.clone(),
            Memo {
                reference: reference.clone(),
                payload,
                body: Some(body.clone()),
            },
        );
        objects
            .history_nodes
            .push((self.projection.nodes.clone(), key, reference.clone()));
        #[cfg(test)]
        {
            self.encoded += 1;
        }
        Ok(reference)
    }
    fn admit_memo(&self) -> Result<()> {
        let durable = self
            .projection
            .nodes
            .lock()
            .map_err(|_| invalid("history projection cache poisoned"))?;
        require(
            durable
                .len()
                .checked_add(self.memo.len())
                .is_some_and(|n| n < CACHE_LIMIT),
            "history cache full / NeedsCold",
        )
    }
    pub(crate) fn result(&self) -> Result<ObjectRef> {
        self.completed
            .clone()
            .ok_or_else(|| invalid("history projection not ready"))
    }
    /// trim 保留同一语义候选和已编码 memo；调用方仅把当轮输出退回原 base batch。
    /// 已花的工作、预算和诊断计数不重置，未接受的 root 从未写入 durable cache。
    pub(crate) fn restart(
        &mut self,
        history: &OperationHistory<ProjectChangeSet>,
        b: &mut Budget,
    ) -> Result<()> {
        let next = self.projection.stepper(
            history,
            self.root.publication_context.project,
            self.root.publication_context.clone(),
            self.pending.clone(),
            b,
        )?;
        self.stack = next.stack;
        self.values = next.values;
        self.root = next.root;
        self.completed = None;
        self.local_at = 0;
        self.local_end = None;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn visited_nodes(&self) -> u64 {
        self.visited
    }
    #[cfg(test)]
    pub(crate) fn encoded_nodes(&self) -> u64 {
        self.encoded
    }
}
