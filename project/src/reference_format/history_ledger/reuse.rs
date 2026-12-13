//! 同一次已验证 cold job 的原因材料目录。这里只借用已完成的 Fact 图，
//! 不授 CAS 存在、权限或域语义信用；调用方仍须实际读取并 hash 每份材料。
use super::*;
use crate::reference_format::native_allocation::Native;
use std::{collections::BTreeMap, mem::size_of};

/// 每个全新 BTree slot 先锁定固定工具链的节点/分裂上界。
/// resident 是单调集合的总节点上界增量；stage 另覆盖真实插入可能分配的路径。
#[cfg_attr(all(test, not(target_arch = "wasm32")), track_caller)]
pub(crate) fn reserve_reuse_tree_insert<K, V>(len: usize, b: &mut Budget) -> Result<()> {
    let mut old = Native(0);
    old.tree::<K, V>(len)
        .ok_or_else(|| budget("reuse tree before allocation"))?;
    let mut new = Native(0);
    new.tree::<K, V>(
        len.checked_add(1)
            .ok_or_else(|| budget("reuse tree count"))?,
    )
    .ok_or_else(|| budget("reuse tree after allocation"))?;
    let mut one = Native(0);
    one.tree::<K, V>(1)
        .ok_or_else(|| budget("reuse tree node allocation"))?;
    // B=6 的实际高度不大于二进制位数；每层最多一个新右节点及一个新根。
    let levels = u64::from(usize::BITS - len.max(1).leading_zeros()) + 3;
    let staged = one
        .0
        .checked_mul(levels)
        .ok_or_else(|| budget("reuse tree split upper"))?;
    b.work(staged)?;
    b.stage(staged)?;
    b.resident(new.0.saturating_sub(old.0))
}

/// new-empty、只插入/原位更新目录的通用分配原语；当前cold标记改用下方dense表。
/// wrapper自身无Clone、
/// From既有map、DerefMut或删除入口。只读Deref可另clone出裸map，但不能导回
/// wrapper；节点prefix付款不能从别的表/状态继承。
/// 同表跨epoch保留节点的allocation付款仍有效，fresh/strong信用另由原epoch判断。
pub(crate) struct AppendOnlyReuseMap<K, V> {
    map: BTreeMap<K, V>,
}
impl<K, V> Default for AppendOnlyReuseMap<K, V> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }
}
impl<K, V> std::ops::Deref for AppendOnlyReuseMap<K, V> {
    type Target = BTreeMap<K, V>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}
impl<K: Ord, V> AppendOnlyReuseMap<K, V> {
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.map.get_mut(key)
    }
    fn insertion_bounds(len: usize) -> Result<(u64, u64)> {
        let mut old = Native(0);
        old.tree::<K, V>(len)
            .ok_or_else(|| budget("append-only tree before allocation"))?;
        let mut new = Native(0);
        new.tree::<K, V>(
            len.checked_add(1)
                .ok_or_else(|| budget("append-only tree count"))?,
        )
        .ok_or_else(|| budget("append-only tree after allocation"))?;
        let mut one = Native(0);
        one.tree::<K, V>(1)
            .ok_or_else(|| budget("append-only tree node allocation"))?;
        let levels = u64::from(usize::BITS - len.max(1).leading_zeros()) + 3;
        let work = one
            .0
            .checked_mul(levels)
            .ok_or_else(|| budget("append-only tree insertion work"))?;
        // Rust 1.100.1 B=6：任意prefix活节点数≤1+(len-1)/5。insert只新增右节点/
        // 新root，旧root保为child；无删除/clone/临时heap节点，故累计alloc=活节点。
        // 早先prefix已付的余量可覆盖后续split；每次真正Vacant.insert前累计至少
        // 付N(len+1)，不是逐次重收所有可能路径，也不是Drop/epoch时退回费用。
        let growth = new
            .0
            .checked_sub(old.0)
            .ok_or_else(|| budget("append-only tree prefix accounting"))?;
        Ok((work, growth))
    }
    pub(crate) fn insert_new(&mut self, key: K, value: V, b: &mut Budget) -> Result<()> {
        let (work, growth) = Self::insertion_bounds(self.map.len())?;
        // 保留原搜索/分裂worst work，先支付再进行原insert所需的entry搜索。
        b.work(work)?;
        let std::collections::btree_map::Entry::Vacant(entry) = self.map.entry(key) else {
            return Err(invalid("append-only insert_new requires an absent key"));
        };
        b.stage(growth)?;
        b.resident(growth)?;
        entry.insert(value);
        Ok(())
    }
    /// 原insert允许替换的窄入口：查找前仍付旧worst work，已有slot不分配节点。
    pub(crate) fn insert_or_replace(
        &mut self,
        key: K,
        value: V,
        b: &mut Budget,
    ) -> Result<Option<V>> {
        let (work, growth) = Self::insertion_bounds(self.map.len())?;
        b.work(work)?;
        match self.map.entry(key) {
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                Ok(Some(entry.insert(value)))
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                b.stage(growth)?;
                b.resident(growth)?;
                entry.insert(value);
                Ok(None)
            }
        }
    }
    /// 原existing-key insert的等价更新，不新增搜索（替换其原搜索）、不分配节点。
    #[cfg(test)]
    pub(crate) fn replace_existing(&mut self, key: &K, value: V) -> Option<V> {
        self.map
            .get_mut(key)
            .map(|old| std::mem::replace(old, value))
    }
}

#[cfg_attr(all(test, not(target_arch = "wasm32")), track_caller)]
pub(crate) fn reserve_reuse_vec_push<T>(values: &mut Vec<T>, b: &mut Budget) -> Result<()> {
    reserve_reuse_vec_push_with(values, b, |values, additional| {
        values
            .try_reserve_exact(additional)
            .map_err(|_| budget("reuse vector allocation failed"))
    })
}

// 唯一生产allocator入口；测试可注入失败或错误capacity，不能构造旧buffer付款信用。
fn reserve_reuse_vec_push_with<T>(
    values: &mut Vec<T>,
    b: &mut Budget,
    grow: impl FnOnce(&mut Vec<T>, usize) -> Result<()>,
) -> Result<()> {
    if values.len() < values.capacity() {
        return Ok(());
    }
    let target = values
        .capacity()
        .checked_mul(2)
        .map(|n| n.max(8))
        .ok_or_else(|| budget("reuse vector capacity"))?;
    let slots = target
        .checked_mul(2)
        .and_then(|n| n.checked_add(8))
        .ok_or_else(|| budget("reuse vector controlled capacity"))?;
    let bytes = (slots as u64)
        .checked_mul(size_of::<T>() as u64)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| budget("reuse vector allocation"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    // 仍先锁定原完整峰值，不因预期capacity较小放宽本次allocation准入。
    b.with_escrow(
        BudgetAllowance {
            visits: 0,
            logical_io: 0,
            work: 0,
            stage: 0,
            resident: bytes,
        },
        |peak| {
            let result = (|| {
                let additional = target - values.len();
                grow(values, additional)?;
                let actual = values.capacity();
                require(
                    actual >= target && actual <= slots,
                    "reuse vector exceeds controlled capacity",
                )?;
                // 普通Vec可能由clone/import产生；每次收整个新buffer与头部，
                // 绝不扣掉old capacity或归还此前消费。只释放本次未用峰值余量。
                let allocated = (actual as u64)
                    .checked_mul(size_of::<T>() as u64)
                    .and_then(|n| n.checked_add(128))
                    .ok_or_else(|| budget("reuse vector actual allocation"))?;
                peak.resident(allocated)
            })();
            if result.is_err() {
                // allocator/guard/计量失败沿原FULL收费，Err不能归还预留授信。
                peak.resident(peak.remaining_allowance().resident)?;
            }
            result
        },
    )
}

/// 两张new-empty scratch Vec的唯一增长拥有者。无Clone/import/DerefMut/底层替换，
/// clear/pop保留同一buffer的付款，不保留旧epoch验证信用；新state Default从0计。
pub(crate) struct ScratchVec<T> {
    values: Vec<T>,
}
impl<T> Default for ScratchVec<T> {
    fn default() -> Self {
        Self { values: Vec::new() }
    }
}
impl<T> std::ops::Deref for ScratchVec<T> {
    type Target = [T];
    fn deref(&self) -> &Self::Target {
        self.values.as_slice()
    }
}
impl<'a, T> IntoIterator for &'a ScratchVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}
impl<T> ScratchVec<T> {
    fn clear(&mut self) {
        self.values.clear();
    }
    fn pop(&mut self) -> Option<T> {
        self.values.pop()
    }
    fn prepare_push(&mut self, b: &mut Budget) -> Result<()> {
        self.prepare_push_with(b, |values, additional| {
            values
                .try_reserve_exact(additional)
                .map_err(|_| budget("scratch vector allocation failed"))
        })
    }
    // 单一生产allocator入口；cfg可注入Err/错误capacity来证明失败烧尽，不授新费用证明。
    fn prepare_push_with(
        &mut self,
        b: &mut Budget,
        grow: impl FnOnce(&mut Vec<T>, usize) -> Result<()>,
    ) -> Result<()> {
        if size_of::<T>() == 0 {
            return require(
                self.values.len() < usize::MAX,
                "scratch ZST length overflow",
            );
        }
        if self.values.len() < self.values.capacity() {
            return Ok(());
        }
        let old = self.values.capacity();
        let target = old
            .checked_mul(2)
            .map(|n| n.max(8))
            .ok_or_else(|| budget("scratch vector capacity"))?;
        let slots = target
            .checked_mul(2)
            .and_then(|n| n.checked_add(8))
            .ok_or_else(|| budget("scratch vector controlled capacity"))?;
        let full = (slots as u64)
            .checked_mul(size_of::<T>() as u64)
            .and_then(|n| n.checked_add(128))
            .ok_or_else(|| budget("scratch vector allocation"))?;
        // 与原generic helper完全相同的先后和fullnew work/stage；不因净增退款。
        b.work(full)?;
        b.stage(full)?;
        b.with_escrow(
            BudgetAllowance {
                visits: 0,
                logical_io: 0,
                work: 0,
                stage: 0,
                resident: full,
            },
            |peak| {
                let result = (|| {
                    let additional = target - self.values.len();
                    grow(&mut self.values, additional)?;
                    let actual = self.values.capacity();
                    // pinned Rust 1.100.1 RawVec::grow_exact以len+additional设置cap，Global不
                    // 把malloc usable_size带入Vec。旧cap只可能来自本拥有者先前成功付款。
                    require(
                        actual >= old && actual == target && actual <= slots,
                        "scratch vector exact controlled capacity changed",
                    )?;
                    let retained = actual
                        .checked_sub(old)
                        .and_then(|n| (n as u64).checked_mul(size_of::<T>() as u64))
                        .and_then(|n| n.checked_add(if old == 0 { 128 } else { 0 }))
                        .ok_or_else(|| budget("scratch vector retained prefix"))?;
                    peak.resident(retained)
                })();
                if result.is_err() {
                    // reserve/guard/计量失败与旧helper一样消耗FULLnew resident；
                    // 不能用裸with_escrow在Err时归还未消费额冒充退款信用。
                    peak.resident(peak.remaining_allowance().resident)?;
                }
                result
            },
        )
    }
    fn push_reserved(&mut self, value: T) -> Result<()> {
        require(
            self.values.len() < self.values.capacity(),
            "scratch push requires prepaid capacity",
        )?;
        self.values.push(value);
        Ok(())
    }
}
// 没有新增付款字段；原包含两Vec的scratch shell/真实future容器费用继续覆盖。
const _: () = assert!(size_of::<ScratchVec<(Key, Fact)>>() == size_of::<Vec<(Key, Fact)>>());

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u8)]
enum FreshFact {
    #[default]
    Unseen,
    Shallow,
    Strong,
}
#[derive(Clone, Copy, Default)]
struct CurrentMarker {
    epoch: u64,
    plan_strong: bool,
    bytes_fresh: bool,
    fact: FreshFact,
}
const _: () = assert!(size_of::<CurrentMarker>() <= 16);

/// 仅当前state的密集标记。source的Arc clone保活真实排名身份，绝不复制旧标记信用。
#[derive(Default)]
pub(crate) struct CurrentReuseMarkers {
    source: super::map::Map,
    project: Option<db::ProjectId>,
    rows: Vec<CurrentMarker>,
    epoch: u64,
    bound: bool,
}
impl CurrentReuseMarkers {
    fn matches(&self, source: &HistoryLedger) -> bool {
        self.bound
            && self.project == source.project
            && self.source.shares_root(&source.map)
            && self.rows.len() == source.map.len()
    }
    fn begin_plan(&mut self, source: &HistoryLedger, b: &mut Budget) -> Result<bool> {
        if !self.matches(source) {
            let count = source.map.len();
            if count > FACTS {
                return Ok(false);
            }
            let allocation = (count as u64)
                .checked_mul(size_of::<CurrentMarker>() as u64)
                .and_then(|n| n.checked_add(size_of::<Vec<CurrentMarker>>() as u64 + 128))
                .ok_or_else(|| budget("reuse marker allocation"))?;
            let left = b.remaining_allowance();
            // 稀疏来源的整表初始化不划算时，在任何扣费/分配前走原完整loader。
            if left.work < allocation || left.stage < allocation || left.resident < allocation {
                return Ok(false);
            }
            b.work(allocation)?;
            b.stage(allocation)?;
            b.resident(allocation)?;
            let mut rows = Vec::new();
            rows.try_reserve_exact(count)
                .map_err(|_| budget("reuse marker allocation failed"))?;
            require(rows.capacity() == count, "reuse marker controlled capacity")?;
            // 上方一次work已覆盖全部zeroing；reserved capacity内不会再分配。
            rows.resize(count, CurrentMarker::default());
            self.source = source.map.clone();
            self.project = source.project;
            self.rows = rows;
            self.epoch = 0;
            self.bound = true;
        }
        self.epoch = self
            .epoch
            .checked_add(1)
            .ok_or_else(|| budget("reuse scratch epoch"))?;
        Ok(true)
    }
    pub(crate) fn bytes_were_read(
        &self,
        source: &HistoryLedger,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work(size_of::<Self>() as u64)?;
        if !self.matches(source) {
            return Ok(false);
        }
        b.work(self.source.rank_lookup_work_upper())?;
        let Some((rank, value)) = self
            .source
            .get_ranked(&Key::Object(reference.role, reference.digest))
        else {
            return Ok(false);
        };
        b.work((2 * size_of::<ObjectRef>() + size_of::<CurrentMarker>()) as u64)?;
        Ok(value.fact.reference.as_ref() == Some(reference)
            && self.rows.get(rank).is_some_and(|row| row.bytes_fresh))
    }
    pub(crate) fn record_fresh_bytes(
        &mut self,
        source: &HistoryLedger,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work(size_of::<Self>() as u64)?;
        if !self.matches(source) {
            return Ok(false);
        }
        b.work(self.source.rank_lookup_work_upper())?;
        let Some((rank, value)) = self
            .source
            .get_ranked(&Key::Object(reference.role, reference.digest))
        else {
            return Ok(false);
        };
        b.work((2 * size_of::<ObjectRef>() + size_of::<CurrentMarker>()) as u64)?;
        if value.fact.reference.as_ref() != Some(reference) {
            return Ok(false);
        }
        let Some(row) = self.rows.get_mut(rank) else {
            return Ok(false);
        };
        row.bytes_fresh = true;
        Ok(true)
    }
    fn commit_fresh_plan(
        &mut self,
        source: &HistoryLedger,
        facts: &[(Key, Fact)],
        b: &mut Budget,
    ) -> Result<bool> {
        b.work(size_of::<Self>() as u64)?;
        if !self.matches(source) {
            return Ok(false);
        }
        let count = facts.len() as u64;
        b.work(
            count
                .checked_mul(size_of::<Fact>() as u64)
                .ok_or_else(|| budget("reuse marker plan scan"))?,
        )?;
        let edges = facts.iter().try_fold(0u64, |n, (_, fact)| {
            n.checked_add(fact.edges.len() as u64)
                .ok_or_else(|| budget("reuse marker plan edges"))
        })?;
        let work = count
            .checked_mul(2)
            .and_then(|n| n.checked_mul(self.source.rank_lookup_work_upper()))
            .and_then(|n| n.checked_add(count.checked_mul(size_of::<Fact>() as u64)?))
            .and_then(|n| n.checked_add(edges.checked_mul(size_of::<Edge>() as u64)?))
            .ok_or_else(|| budget("reuse marker commit work"))?;
        // 两遍排名和完整事实比较先整体付费；全部预检成功前不升级任何事实。
        b.work(work)?;
        for (key, fact) in facts {
            let Some((rank, value)) = self.source.get_ranked(key) else {
                return Ok(false);
            };
            let Some(row) = self.rows.get(rank) else {
                return Ok(false);
            };
            if row.epoch != self.epoch
                || (fact.complete && !row.plan_strong)
                || (fact.reference.is_some() && !row.bytes_fresh)
                || if fact.complete {
                    value.fact.as_ref() != fact
                } else {
                    fact.reference.is_none()
                        || !fact.edges.is_empty()
                        || value.fact.reference != fact.reference
                }
            {
                return Ok(false);
            }
        }
        for (key, fact) in facts {
            let (rank, _) = self
                .source
                .get_ranked(key)
                .ok_or_else(|| invalid("preflighted reuse marker missing"))?;
            let state = if fact.complete {
                FreshFact::Strong
            } else {
                FreshFact::Shallow
            };
            let row = self
                .rows
                .get_mut(rank)
                .ok_or_else(|| invalid("preflighted reuse marker rank outside table"))?;
            row.fact = row.fact.max(state);
        }
        Ok(true)
    }
}

/// 一次state验证内复用scratch容量；失败的候选epoch永不升级为已鲜读事实。
#[derive(Default)]
pub(crate) struct ReuseCauseScratch {
    facts: ScratchVec<(Key, Fact)>,
    pending: ScratchVec<(Key, bool, u32)>,
    pub(crate) markers: CurrentReuseMarkers,
}
impl ReuseCauseScratch {
    pub(crate) fn planned_facts(&self) -> &[(Key, Fact)] {
        &self.facts
    }
    pub(crate) fn commit_verified_plan(
        &mut self,
        source: &HistoryLedger,
        b: &mut Budget,
    ) -> Result<Option<CommittedPlan<'_>>> {
        if !self.markers.commit_fresh_plan(source, &self.facts, b)? {
            return Ok(None);
        }
        // 唯一receipt构造处。借用同时冻结来源Map与整批Fact，不能换正文后沿用证明。
        Ok(Some(CommittedPlan {
            source: &self.markers.source,
            project: self.markers.project,
            facts: &self.facts,
        }))
    }
    #[cfg(test)]
    pub(crate) fn commit_fresh_plan(
        &mut self,
        source: &HistoryLedger,
        b: &mut Budget,
    ) -> Result<bool> {
        Ok(self.commit_verified_plan(source, b)?.is_some())
    }
    #[cfg(test)]
    pub(crate) fn visited_now(&self) -> impl Iterator<Item = (&Key, bool)> {
        self.facts
            .iter()
            .enumerate()
            .filter_map(|(at, (key, fact))| {
                (!self.facts[at + 1..].iter().any(|(other, _)| other == key))
                    .then_some((key, fact.complete))
            })
    }
}

/// 整批fresh与完整Fact预检成功的只读借用；没有外部构造、Default或导入入口。
pub(crate) struct CommittedPlan<'a> {
    source: &'a super::map::Map,
    project: Option<db::ProjectId>,
    facts: &'a [(Key, Fact)],
}
impl CommittedPlan<'_> {
    pub(crate) fn iter(&self) -> impl Iterator<Item = CommittedFact<'_>> {
        self.facts.iter().map(|(key, fact)| CommittedFact {
            source: self.source,
            project: self.project,
            key: *key,
            fact,
        })
    }
}
pub(crate) struct CommittedFact<'a> {
    source: &'a super::map::Map,
    project: Option<db::ProjectId>,
    key: Key,
    fact: &'a Fact,
}
impl CommittedFact<'_> {
    pub(crate) fn pair(&self) -> (Key, &Fact) {
        (self.key, self.fact)
    }
    /// 复用刚完成的整批完整Fact比较，不再次lookup/Eq/define相同事实。
    /// 只对同源Map的完整Object授no-op证明；其它事实保留原序列与准入。
    pub(crate) fn complete_object_reference_for(
        &self,
        source: &HistoryLedger,
        b: &mut Budget,
    ) -> Result<Option<&ObjectRef>> {
        b.work((size_of::<Self>() + size_of::<Key>() + size_of::<Fact>()) as u64)?;
        if self.project != source.project || !self.source.shares_root(&source.map) {
            return Ok(None);
        }
        let Key::Object(role, digest) = self.key else {
            return Ok(None);
        };
        let Some(reference) = &self.fact.reference else {
            return Ok(None);
        };
        if !self.fact.complete || reference.role != role || reference.digest != digest {
            return Ok(None);
        }
        Ok(Some(reference))
    }
}

impl HistoryLedger {
    /// 只识别向同一已验证账本重复define必为no-op的完整不可变Object。
    /// Image等虚拟事实可能重绑表示，浅事实也不在此优化的证明范围。
    #[cfg(test)]
    pub(crate) fn inherited_object_fact_is_noop(
        &self,
        key: Key,
        fact: &Fact,
        b: &mut Budget,
    ) -> Result<bool> {
        let Key::Object(role, digest) = key else {
            return Ok(false);
        };
        let Some(reference) = &fact.reference else {
            return Ok(false);
        };
        if !fact.complete || reference.role != role || reference.digest != digest {
            return Ok(false);
        }
        // 原固定AVL路径分配上界保守覆盖只读查找；比较前单独付完整有序边扫描。
        // 无新容器、stage/resident预留或旧费用退款。
        b.work(self.map.allocation_bound())?;
        let Some(old) = self.map.get(&key) else {
            return Ok(false);
        };
        let comparison = (fact.edges.len() as u64)
            .checked_mul(size_of::<Edge>() as u64)
            .and_then(|n| n.checked_add(size_of::<Fact>() as u64))
            .ok_or_else(|| budget("inherited object fact comparison work"))?;
        b.work(comparison)?;
        Ok(old.fact.complete && old.fact.as_ref() == fact)
    }

    /// 从 exact immutable entry 出发保留强/浅区别。任何尚不能证明完整的节点
    /// 都返回 None，调用方走原 loader；不能把未知节点猜成叶子。
    pub(crate) fn reuse_cause_plan(
        &self,
        root: Key,
        reference: &ObjectRef,
        verified_here: &BTreeMap<Key, bool>,
        scratch: &mut ReuseCauseScratch,
        b: &mut Budget,
    ) -> Result<bool> {
        reference.check(
            self.project
                .ok_or_else(|| invalid("reuse ledger project missing"))?,
            reference.role,
        )?;
        let Some(value) = self.map.get(&root) else {
            return Ok(false);
        };
        let root_matches = if let Some(actual) = &value.fact.reference {
            actual == reference
        } else {
            // 只能从真实ImageId别名进入其exact已验证Image对象；其它虚拟根不作为入口。
            matches!(root, Key::Image(_, _))
                && value.fact.edges.as_ref() == [Edge::object(reference)]
        };
        if !root_matches || !value.fact.complete {
            return Ok(false);
        }
        if !scratch.markers.begin_plan(self, b)? {
            return Ok(false);
        }
        scratch.facts.clear();
        scratch.pending.clear();
        scratch.pending.prepare_push(b)?;
        scratch.pending.push_reserved((root, true, 0u32))?;
        while let Some((key, strong, depth)) = scratch.pending.pop() {
            require(depth <= FACTS as u32, "reuse cause depth")?;
            b.work(size_of::<(Key, Fact)>() as u64)?;
            if verified_here.get(&key).is_some_and(|full| *full || !strong) {
                continue;
            }
            b.work(self.map.rank_lookup_work_upper())?;
            let Some((rank, value)) = self.map.get_ranked(&key) else {
                return Ok(false);
            };
            let Some(row) = scratch.markers.rows.get_mut(rank) else {
                return Ok(false);
            };
            if row.fact == FreshFact::Strong
                || (row.fact == FreshFact::Shallow && !strong)
                || (row.epoch == scratch.markers.epoch && (row.plan_strong || !strong))
            {
                continue;
            }
            let fact = &value.fact;
            if (strong && !fact.complete) || (!strong && fact.reference.is_none()) {
                return Ok(false);
            }
            row.epoch = scratch.markers.epoch;
            row.plan_strong = strong;
            scratch.facts.prepare_push(b)?;
            if strong {
                scratch.facts.push_reserved((key, fact.as_ref().clone()))?;
                for edge in fact.edges.iter().rev() {
                    scratch.pending.prepare_push(b)?;
                    scratch
                        .pending
                        .push_reserved((edge.key, !edge.shallow, depth + 1))?;
                }
            } else {
                // 只重新读取浅材料时，不把旧完整邻接抬升成这次已验证的强边。
                b.work(32)?;
                b.stage(32)?;
                b.resident(32)?;
                scratch.facts.push_reserved((
                    key,
                    Fact {
                        reference: fact.reference.clone(),
                        edges: Arc::from([]),
                        complete: false,
                    },
                ))?;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "reuse_tests.rs"]
mod tests;
