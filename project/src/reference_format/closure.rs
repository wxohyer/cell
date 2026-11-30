//! 只读验证库存：保存完整typed身份，不提供作者或领域语义权威。
//! 老库存共享不可变节点，只为实际新建的metadata节点收费。
use super::*;
use std::{cmp::Ordering, sync::Arc};

// 保留预算原code和消耗，并补充实际metadata申请位置以便定位失败。
fn resident_context(b: &mut Budget, bytes: u64, phase: &str) -> Result<()> {
    b.resident(bytes).map_err(|mut error| {
        error.message = format!("closure {phase}: {}", error.message);
        error
    })
}

#[derive(Clone)]
pub(crate) struct VerifiedRefs {
    project: db::ProjectId,
    root: Option<Arc<Node>>,
}
struct Node {
    value: ObjectRef,
    left: Option<Arc<Node>>,
    right: Option<Arc<Node>>,
    height: u8,
}
fn height(node: &Option<Arc<Node>>) -> u8 {
    node.as_ref().map_or(0, |node| node.height)
}
fn compare(a: &ObjectRef, c: &ObjectRef) -> Ordering {
    a.role.cmp(&c.role).then_with(|| a.digest.cmp(&c.digest))
}
fn node(
    value: ObjectRef,
    left: Option<Arc<Node>>,
    right: Option<Arc<Node>>,
    b: &mut Budget,
) -> Result<Arc<Node>> {
    let bytes = (std::mem::size_of::<Node>() + 4 * std::mem::size_of::<usize>()) as u64;
    b.work(bytes)?;
    b.stage(bytes)?;
    resident_context(b, bytes, "node")?;
    let height = height(&left)
        .max(height(&right))
        .checked_add(1)
        .ok_or_else(|| budget("verified reference tree height"))?;
    Ok(Arc::new(Node {
        value,
        left,
        right,
        height,
    }))
}
fn balance(
    value: ObjectRef,
    left: Option<Arc<Node>>,
    right: Option<Arc<Node>>,
    b: &mut Budget,
) -> Result<Arc<Node>> {
    if height(&left) > height(&right).saturating_add(1) {
        let l = left
            .as_ref()
            .ok_or_else(|| invalid("verified left balance"))?;
        if height(&l.left) >= height(&l.right) {
            return node(
                l.value.clone(),
                l.left.clone(),
                Some(node(value, l.right.clone(), right, b)?),
                b,
            );
        }
        let m = l
            .right
            .as_ref()
            .ok_or_else(|| invalid("verified left middle"))?;
        return node(
            m.value.clone(),
            Some(node(l.value.clone(), l.left.clone(), m.left.clone(), b)?),
            Some(node(value, m.right.clone(), right, b)?),
            b,
        );
    }
    if height(&right) > height(&left).saturating_add(1) {
        let r = right
            .as_ref()
            .ok_or_else(|| invalid("verified right balance"))?;
        if height(&r.right) >= height(&r.left) {
            return node(
                r.value.clone(),
                Some(node(value, left, r.left.clone(), b)?),
                r.right.clone(),
                b,
            );
        }
        let m = r
            .left
            .as_ref()
            .ok_or_else(|| invalid("verified right middle"))?;
        return node(
            m.value.clone(),
            Some(node(value, left, m.left.clone(), b)?),
            Some(node(r.value.clone(), m.right.clone(), r.right.clone(), b)?),
            b,
        );
    }
    node(value, left, right, b)
}
fn insert(at: &Option<Arc<Node>>, value: &ObjectRef, b: &mut Budget) -> Result<Arc<Node>> {
    let Some(old) = at else {
        return node(value.clone(), None, None, b);
    };
    b.work((std::mem::size_of::<Node>() + std::mem::size_of::<ObjectRef>()) as u64)?;
    match compare(value, &old.value) {
        Ordering::Equal => {
            require(value == &old.value, "verified reference identity conflict")?;
            Ok(old.clone())
        }
        Ordering::Less => balance(
            old.value.clone(),
            Some(insert(&old.left, value, b)?),
            old.right.clone(),
            b,
        ),
        Ordering::Greater => balance(
            old.value.clone(),
            old.left.clone(),
            Some(insert(&old.right, value, b)?),
            b,
        ),
    }
}
fn same_nodes(a: &Option<Arc<Node>>, c: &Option<Arc<Node>>) -> bool {
    match (a, c) {
        (None, None) => true,
        (Some(a), Some(c)) => Arc::ptr_eq(a, c),
        _ => false,
    }
}
fn build_sorted(values: &[ObjectRef], b: &mut Budget) -> Result<Option<Arc<Node>>> {
    if values.is_empty() {
        return Ok(None);
    }
    let middle = values.len() / 2;
    Ok(Some(node(
        values[middle].clone(),
        build_sorted(&values[..middle], b)?,
        build_sorted(&values[middle + 1..], b)?,
        b,
    )?))
}
/// 任意高度的两个已排序AVL子树间插入一个pivot；每个真实新节点仍完整收费。
fn join(
    left: Option<Arc<Node>>,
    value: ObjectRef,
    right: Option<Arc<Node>>,
    b: &mut Budget,
) -> Result<Arc<Node>> {
    if height(&left) > height(&right).saturating_add(1) {
        let l = left.as_ref().ok_or_else(|| invalid("verified join left"))?;
        b.work(std::mem::size_of::<Node>() as u64)?;
        let tail = join(l.right.clone(), value, right, b)?;
        return balance(l.value.clone(), l.left.clone(), Some(tail), b);
    }
    if height(&right) > height(&left).saturating_add(1) {
        let r = right
            .as_ref()
            .ok_or_else(|| invalid("verified join right"))?;
        b.work(std::mem::size_of::<Node>() as u64)?;
        let head = join(left, value, r.left.clone(), b)?;
        return balance(r.value.clone(), Some(head), r.right.clone(), b);
    }
    node(value, left, right, b)
}
/// 已排序delta一次按旧树分区，同批共享祖先只重建一次；不是免收已分配节点费用。
fn merge_sorted(
    at: &Option<Arc<Node>>,
    values: &[ObjectRef],
    b: &mut Budget,
) -> Result<Option<Arc<Node>>> {
    if values.is_empty() {
        return Ok(at.clone());
    }
    let Some(old) = at else {
        return build_sorted(values, b);
    };
    let levels = u64::from(usize::BITS - values.len().leading_zeros());
    b.work(
        (levels + 2)
            .checked_mul(2 * std::mem::size_of::<ObjectRef>() as u64)
            .and_then(|n| n.checked_add(std::mem::size_of::<Node>() as u64))
            .ok_or_else(|| budget("verified delta comparison work"))?,
    )?;
    let (left_values, right_values) =
        match values.binary_search_by(|value| compare(value, &old.value)) {
            Ok(index) => {
                require(
                    values[index] == old.value,
                    "verified reference identity conflict",
                )?;
                (&values[..index], &values[index + 1..])
            }
            Err(index) => (&values[..index], &values[index..]),
        };
    let left = merge_sorted(&old.left, left_values, b)?;
    let right = merge_sorted(&old.right, right_values, b)?;
    if same_nodes(&left, &old.left) && same_nodes(&right, &old.right) {
        return Ok(Some(old.clone()));
    }
    Ok(Some(join(left, old.value.clone(), right, b)?))
}
impl VerifiedRefs {
    pub(crate) fn new(project: db::ProjectId) -> Self {
        Self {
            project,
            root: None,
        }
    }
    pub(crate) fn project(&self) -> db::ProjectId {
        self.project
    }
    /// 借用同一已验证库存的完整Ref列表；不读取payload或授予任何新语义/存储信用。
    pub(crate) fn collect_exact_refs(&self, b: &mut Budget) -> Result<Vec<ObjectRef>> {
        self.collect_exact(b, ObjectRef::clone)
    }
    /// The Ready seal keeps this verified inventory alive across its reads.
    /// Sorting borrowed references avoids constructing a second owned list.
    pub(crate) fn borrow_exact_refs(&self, b: &mut Budget) -> Result<Vec<&ObjectRef>> {
        self.collect_exact(b, |reference| reference)
    }
    fn collect_exact<'a, T>(
        &'a self,
        b: &mut Budget,
        project: impl Fn(&'a ObjectRef) -> T,
    ) -> Result<Vec<T>> {
        const _: () = assert!(!std::mem::needs_drop::<ObjectRef>());
        fn count(
            at: Option<&Node>,
            project: db::ProjectId,
            depth: u16,
            b: &mut Budget,
        ) -> Result<(usize, u16)> {
            let Some(at) = at else { return Ok((0, depth)) };
            require(depth <= 128, "verified inventory collection depth")?;
            b.work((std::mem::size_of::<Node>() + std::mem::size_of::<ObjectRef>()) as u64)?;
            let Node {
                value,
                left,
                right,
                height: stored_height,
            } = at;
            value.check(project, value.role)?;
            let expected_height = height(left)
                .max(height(right))
                .checked_add(1)
                .ok_or_else(|| budget("verified inventory collection height overflow"))?;
            require(
                *stored_height == expected_height,
                "verified inventory collection height",
            )?;
            let (left_count, left_depth) = count(left.as_deref(), project, depth + 1, b)?;
            let (right_count, right_depth) = count(right.as_deref(), project, depth + 1, b)?;
            Ok((
                left_count
                    .checked_add(right_count)
                    .and_then(|n| n.checked_add(1))
                    .ok_or_else(|| budget("verified inventory collection count"))?,
                left_depth.max(right_depth),
            ))
        }
        fn collect<'a, T>(
            at: Option<&'a Node>,
            values: &mut Vec<T>,
            project: &impl Fn(&'a ObjectRef) -> T,
        ) {
            if let Some(at) = at {
                collect(at.left.as_deref(), values, project);
                values.push(project(&at.value));
                collect(at.right.as_deref(), values, project);
            }
        }
        let (count, depth) = count(self.root.as_deref(), self.project, 0, b)?;
        let slots = if count == 0 {
            0
        } else {
            count
                .checked_mul(2)
                .and_then(|n| n.checked_add(8))
                .ok_or_else(|| budget("verified inventory Vec capacity"))?
        };
        let mut native = super::native_allocation::Native(0);
        native
            .vector::<T>(slots)
            .ok_or_else(|| budget("verified inventory Vec native allocation"))?;
        let traversal = (count as u64)
            .checked_mul(
                (std::mem::size_of::<Node>() + 2 * std::mem::size_of::<ObjectRef>()) as u64,
            )
            .ok_or_else(|| budget("verified inventory collection traversal"))?;
        let stack = u64::from(depth)
            .checked_mul((4 * std::mem::size_of::<usize>()) as u64)
            .ok_or_else(|| budget("verified inventory collection stack"))?;
        let allocation = native
            .0
            .checked_add(stack)
            .ok_or_else(|| budget("verified inventory collection metadata"))?;
        b.work(
            traversal
                .checked_add(allocation)
                .ok_or_else(|| budget("verified inventory collection work"))?,
        )?;
        b.stage(allocation)?;
        resident_context(b, allocation, "complete Ref Vec")?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| budget("verified inventory collection allocation failed"))?;
        require(
            values.capacity() <= slots,
            "verified inventory collection controlled capacity",
        )?;
        collect(self.root.as_deref(), &mut values, &project);
        require(
            values.len() == count,
            "verified inventory collection count changed",
        )?;
        Ok(values)
    }
    /// 仅是已经校验字节/类型的完整身份membership，不展开children，也不授予语义信用。
    pub(crate) fn contains_exact(&self, reference: &ObjectRef, b: &mut Budget) -> Result<bool> {
        reference.check(self.project, reference.role)?;
        let mut at = self.root.as_ref();
        while let Some(node) = at {
            // 派生metadata比较按实际work收费；没有再读/解码领域或CAS对象。
            b.work((std::mem::size_of::<Node>() + std::mem::size_of::<ObjectRef>()) as u64)?;
            at = match compare(reference, &node.value) {
                Ordering::Equal => {
                    require(
                        reference == &node.value,
                        "verified reference identity conflict",
                    )?;
                    return Ok(true);
                }
                Ordering::Less => node.left.as_ref(),
                Ordering::Greater => node.right.as_ref(),
            };
        }
        Ok(false)
    }
    /// 只在原reader已完成该对象的bytes/type验证后登记；不能把wire D直接送入此入口。
    pub(crate) fn record_verified(&mut self, reference: &ObjectRef, b: &mut Budget) -> Result<()> {
        if !self.contains_exact(reference, b)? {
            self.root = Some(insert(&self.root, reference, b)?);
        }
        Ok(())
    }
    fn shares_root(&self, other: &Self) -> bool {
        self.project == other.project
            && match (&self.root, &other.root) {
                (None, None) => true,
                (Some(a), Some(c)) => Arc::ptr_eq(a, c),
                _ => false,
            }
    }
}

/// 完整reader已经实际验证的必要对象。source冻结不变；observed不能倒灌source。
pub(crate) struct RequiredCollector {
    source: VerifiedRefs,
    borrowed_source: bool,
    refs: Vec<ObjectRef>,
}
pub(crate) struct VerifiedRequired {
    source: VerifiedRefs,
    borrowed_source: bool,
    observed: VerifiedRefs,
    introduced: Vec<ObjectRef>,
}
impl RequiredCollector {
    pub(crate) fn new(
        project: db::ProjectId,
        source: Option<&VerifiedRefs>,
        b: &mut Budget,
    ) -> Result<Self> {
        let bytes = (std::mem::size_of::<Self>() + std::mem::size_of::<VerifiedRequired>()) as u64;
        b.work(bytes)?;
        b.stage(bytes)?;
        resident_context(b, bytes, "collector header")?;
        require(
            source.is_none_or(|v| v.project == project),
            "required inventory project",
        )?;
        Ok(Self {
            source: source
                .cloned()
                .unwrap_or_else(|| VerifiedRefs::new(project)),
            borrowed_source: source.is_some(),
            refs: Vec::new(),
        })
    }
    pub(crate) fn has_source_exact(&self, reference: &ObjectRef, b: &mut Budget) -> Result<bool> {
        Ok(self.borrowed_source && self.source.contains_exact(reference, b)?)
    }
    pub(crate) fn record_verified(&mut self, reference: &ObjectRef, b: &mut Budget) -> Result<()> {
        b.work(std::mem::size_of::<ObjectRef>() as u64)?;
        if self.source.contains_exact(reference, b)? {
            return Ok(());
        }
        if self.refs.len() == self.refs.capacity() {
            let cap = self
                .refs
                .capacity()
                .checked_mul(2)
                .map(|n| n.max(8))
                .ok_or_else(|| budget("required inventory capacity"))?;
            let bytes = (cap as u64)
                .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
                .ok_or_else(|| budget("required inventory allocation"))?;
            b.work(bytes)?;
            b.stage(bytes)?;
            resident_context(b, bytes, "collector Vec growth")?;
            self.refs.reserve_exact(cap - self.refs.len());
        }
        self.refs.push(reference.clone());
        Ok(())
    }
    pub(crate) fn include_verified(&mut self, values: &VerifiedRefs, b: &mut Budget) -> Result<()> {
        require(
            self.source.project == values.project,
            "required included project",
        )?;
        fn walk(
            at: &Option<Arc<Node>>,
            into: &mut RequiredCollector,
            b: &mut Budget,
        ) -> Result<()> {
            if let Some(node) = at {
                walk(&node.left, into, b)?;
                into.record_verified(&node.value, b)?;
                walk(&node.right, into, b)?;
            }
            Ok(())
        }
        walk(&values.root, self, b)
    }
    pub(crate) fn finish(mut self, b: &mut Budget) -> Result<VerifiedRequired> {
        let count = self.refs.len() as u64;
        let levels = u64::from(usize::BITS - self.refs.len().leading_zeros());
        b.work(
            count
                .checked_mul(levels + 4)
                .and_then(|n| n.checked_mul(2 * std::mem::size_of::<ObjectRef>() as u64))
                .ok_or_else(|| budget("required inventory sort work"))?,
        )?;
        self.refs.sort_unstable_by(compare);
        for pair in self.refs.windows(2) {
            if compare(&pair[0], &pair[1]) == Ordering::Equal {
                require(pair[0] == pair[1], "required inventory identity conflict")?;
            }
        }
        self.refs.dedup_by(|a, c| compare(a, c) == Ordering::Equal);
        let observed = VerifiedRefs {
            project: self.source.project,
            root: merge_sorted(&self.source.root, &self.refs, b)?,
        };
        Ok(VerifiedRequired {
            source: self.source,
            borrowed_source: self.borrowed_source,
            observed,
            introduced: self.refs,
        })
    }
}
impl VerifiedRequired {
    pub(crate) fn observed(&self) -> &VerifiedRefs {
        &self.observed
    }
    /// 原reader没有借用旧库存时，observed才列出该次完整验证的全部材料。
    /// 这只是内部来源形状guard；不替代当前逐Ref鲜读、权限或领域准入验证。
    pub(crate) fn has_complete_inventory(&self) -> bool {
        !self.borrowed_source && self.source.root.is_none()
    }
}
#[derive(Clone)]
pub(crate) struct VerifiedCoverage {
    state: ObjectRef,
    epoch: crate::ProjectEditSessionId,
    ordinal: u64,
    refs: VerifiedRefs,
    #[cfg(test)]
    declared_logical: u128,
}
impl VerifiedCoverage {
    pub(crate) fn baseline(
        project: db::ProjectId,
        state: ObjectRef,
        epoch: crate::ProjectEditSessionId,
        ordinal: u64,
        required: &VerifiedRequired,
        b: &mut Budget,
    ) -> Result<Self> {
        state.check(project, Role::StateRoot)?;
        require(
            !required.borrowed_source && required.observed.contains_exact(&state, b)?,
            "baseline requires complete verified root",
        )?;
        Ok(Self {
            state,
            epoch,
            ordinal,
            refs: required.observed.clone(),
            #[cfg(test)]
            declared_logical: 0,
        })
    }
    pub(crate) fn refs(&self) -> &VerifiedRefs {
        &self.refs
    }
    #[cfg(test)]
    pub(crate) fn declared_logical_bytes(&self) -> u128 {
        self.declared_logical
    }
    pub(crate) fn observed_for(
        &self,
        required: &VerifiedRequired,
        b: &mut Budget,
    ) -> Result<VerifiedRefs> {
        require(
            self.refs.project == required.observed.project,
            "closure observed project",
        )?;
        if required.borrowed_source {
            require(
                required.source.shares_root(&self.refs),
                "closure original source inventory changed",
            )?;
            return Ok(required.observed.clone());
        }
        // Save完整后态A不能覆盖掉C里已付费的extra浅层byte库存。
        Ok(VerifiedRefs {
            project: self.refs.project,
            root: merge_sorted(&self.refs.root, &required.introduced, b)?,
        })
    }
    pub(crate) fn audit_frame(
        &self,
        frame_ref: &ObjectRef,
        frame: &WalFrame,
        required: &VerifiedRequired,
        declared: &super::declared::VerifiedDeclared,
        b: &mut Budget,
    ) -> Result<Self> {
        frame_ref.check(self.refs.project, Role::WalFrame)?;
        require(
            frame.source == self.state
                && frame.epoch == self.epoch
                && self.ordinal.checked_add(1) == Some(frame.sequence),
            "closure original source/epoch/ordinal",
        )?;
        require(
            !required.borrowed_source || required.source.shares_root(&self.refs),
            "closure original source inventory changed",
        )?;
        require(
            required.observed.contains_exact(&frame.state, b)?,
            "closure actual target StateRoot missing",
        )?;
        let count = declared.refs().len() as u64;
        let levels = u64::from(usize::BITS - declared.refs().len().leading_zeros());
        let bytes = count
            .checked_mul(std::mem::size_of::<&ObjectRef>() as u64)
            .ok_or_else(|| budget("declared comparison metadata"))?;
        b.stage(bytes)?;
        resident_context(b, bytes, "declaration claims")?;
        b.work(
            count
                .checked_mul(levels + 4)
                .and_then(|n| n.checked_mul(2 * std::mem::size_of::<ObjectRef>() as u64))
                .ok_or_else(|| budget("declared comparison work"))?,
        )?;
        let mut claims: Vec<_> = declared.refs().iter().collect();
        claims.sort_unstable_by(|a, c| compare(a, c));
        let mut at = 0;
        for value in &required.introduced {
            if self.refs.contains_exact(value, b)? {
                continue;
            }
            while at < claims.len() && compare(claims[at], value) == Ordering::Less {
                b.work((2 * std::mem::size_of::<ObjectRef>()) as u64)?;
                at += 1;
            }
            b.work((2 * std::mem::size_of::<ObjectRef>()) as u64)?;
            require(
                claims
                    .get(at)
                    .is_some_and(|claim| compare(value, claim) == Ordering::Equal),
                "WAL declaration omitted an actual required object",
            )?;
            require(
                value == claims[at],
                "closure declared complete identity mismatch",
            )?;
        }
        let mut refs = self.observed_for(required, b)?;
        // 已验证额外D只给对象自身浅层byte库存；未来强使用仍须完整语义验证。
        for value in declared.refs() {
            refs.record_verified(value, b)?;
        }
        refs.record_verified(frame_ref, b)?;
        // 每段声明本身全部计费；Save即时covered只保此审计账，不新加ordinary64MiB池。
        let mut account = QuotaSet::default();
        for values in declared.refs().chunks(1024) {
            account = account.admit(self.refs.project, values.iter().cloned(), b)?;
        }
        let account = account.admit(self.refs.project, [frame_ref.clone()], b)?;
        #[cfg(not(test))]
        let _ = account;
        Ok(Self {
            state: frame.state.clone(),
            epoch: self.epoch,
            ordinal: frame.sequence,
            refs,
            #[cfg(test)]
            declared_logical: account.logical_bytes(),
        })
    }
    /// 已完整验证的最新Save证明所需材料并入同一CP来源；不改变该CP坐标。
    pub(crate) fn include_verified(&mut self, other: &VerifiedRefs, b: &mut Budget) -> Result<()> {
        require(
            self.refs.project == other.project,
            "coverage verification project",
        )?;
        fn walk(at: &Option<Arc<Node>>, target: &mut VerifiedRefs, b: &mut Budget) -> Result<()> {
            if let Some(n) = at {
                walk(&n.left, target, b)?;
                target.record_verified(&n.value, b)?;
                walk(&n.right, target, b)?;
            }
            Ok(())
        }
        walk(&other.root, &mut self.refs, b)
    }
}
