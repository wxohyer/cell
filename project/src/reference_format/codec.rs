use super::*;
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{BlobId, ProjectId};
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, io::Write, sync::Arc};

mod binary;
#[cfg(test)]
mod escrow_tests;
#[cfg(test)]
mod object_persist_tests;
mod projection_commitment;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod read_length_tests;
#[cfg(not(target_arch = "wasm32"))]
mod resident_trace;
#[cfg(test)]
mod role_encode_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod visit_trace;
pub(crate) use projection_commitment::{
    JsonShapeBounds, LockedProjectionBudgets, RegularEventProjectionCommitment, RegularWalShape,
};

/// 原作业各轴的有限额度。它只是数值承诺，不创建新预算或重置累计费用。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct BudgetAllowance {
    pub(crate) visits: u64,
    pub(crate) logical_io: u64,
    pub(crate) work: u64,
    pub(crate) stage: u64,
    pub(crate) resident: u64,
}
impl BudgetAllowance {
    pub(crate) fn checked_add(self, other: Self) -> Result<Self> {
        let add = |a: u64, b: u64| {
            a.checked_add(b)
                .ok_or_else(|| budget("combined job allowance overflow"))
        };
        Ok(Self {
            visits: add(self.visits, other.visits)?,
            logical_io: add(self.logical_io, other.logical_io)?,
            work: add(self.work, other.work)?,
            stage: add(self.stage, other.stage)?,
            resident: add(self.resident, other.resident)?,
        })
    }
}

/// Fixed, bounded attribution for an exhausted visit allowance. This never
/// changes admission or refunds a visit; no document/input data is captured.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub(crate) enum VisitPhase {
    Other,
    Domain,
    HistoryProjection,
    HistoryLedger,
    FactEncode,
    ResultIndex,
    StateIndex,
    WalIndex,
}
pub(crate) const MAINTENANCE_SLICE_VISITS: u64 = 1024;
pub(crate) const MAINTENANCE_SLICE_WORK: u64 = 1024 * 1024;
pub(crate) const MAINTENANCE_SLICE_STAGE: u64 = 1024 * 1024;
/// Independent axes; usage is charged before each read/parse/hash/write pass.
/// This models controlled work and storage, not allocator RSS or CPU cycles.
pub(crate) struct Budget {
    phase: VisitPhase,
    visit_attempts: [u64; 8],
    visit_charged: u64,
    visit_exhausted: bool,
    visits: u64,
    logical_io: u64,
    work: u64,
    staged: u64,
    resident: u64,
    retention: Option<retention::ReadCapture>,
    pack_source: Option<PackSource>,
}

#[derive(Clone)]
enum PackSource {
    Published(Arc<PackReader>),
    #[cfg(test)]
    Fixture,
}

struct PackReader {
    project: ProjectId,
    root: BlobId,
    pages: pack_store::PageCache,
}

impl Budget {
    pub(crate) const HOT_WORK_UNITS: u64 = 512 << 20;
    pub(crate) const HOT_STAGED_BYTES: u64 = 64 << 20;
    pub(crate) const HOT_RESIDENT_BYTES: u64 = 64 << 20;
    pub(crate) const COLD_RESIDENT_BYTES: u64 = 2048 << 20;

    pub(crate) fn set_retention_capture(&mut self, capture: retention::ReadCapture) {
        self.retention = Some(capture);
    }
    pub(crate) fn bind_pack(&mut self, head: &Head) -> Result<()> {
        let root = head
            .pack_index
            .ok_or_else(|| invalid("missing HEAD pack index"))?;
        if let Some(PackSource::Published(reader)) = &self.pack_source
            && reader.project == head.project
            && reader.root == root
        {
            return Ok(());
        }
        self.pack_source = Some(PackSource::Published(Arc::new(PackReader {
            project: head.project,
            root,
            pages: pack_store::PageCache::default(),
        })));
        Ok(())
    }
    pub(crate) fn pack_is_bound(&self) -> bool {
        match &self.pack_source {
            Some(PackSource::Published(_)) => true,
            _ => false,
        }
    }
    pub(super) fn record_retention_archive_image(&self, reference: &ObjectRef) -> Result<()> {
        if let Some(capture) = &self.retention {
            capture.archive_image(reference)?;
        }
        Ok(())
    }
    /// 一个接受前准备作业只建立一次总额度。领域语义仍使用原 Hot 上限；
    /// 历史精确准入在让出 Host 后消费该作业剩余额度，More、trim 与续接均不重置。
    /// 这不是已接受 pending/WAL 的额度，也不提高其驻留、逻辑字节或历史上限。
    /// 新多 owner 资源元数据可在原作业捕获时，从此原池剩余额度一次重分配 visits；
    /// 领域动作和后续 More/重试不借此重新获得 Hot/Cold 预算。
    pub(crate) fn reference_preparation() -> Result<(Self, Self)> {
        let mut original = Self::cold();
        let hot = Self::hot().remaining_allowance();
        let semantic = original.take_allowance(
            hot.visits,
            hot.logical_io,
            hot.work,
            hot.stage,
            hot.resident,
        )?;
        Ok((semantic, original))
    }
    pub(crate) fn remaining_allowance(&self) -> BudgetAllowance {
        BudgetAllowance {
            visits: self.visits,
            logical_io: self.logical_io,
            work: self.work,
            stage: self.staged,
            resident: self.resident,
        }
    }

    /// move原作业及其累计诊断；留下零额度占位，不生成新的Hot/Cold。
    pub(crate) fn take_remaining(&mut self) -> Self {
        let empty = Self {
            phase: self.phase,
            visit_attempts: [0; 8],
            visit_charged: 0,
            visit_exhausted: false,
            visits: 0,
            logical_io: 0,
            work: 0,
            staged: 0,
            resident: 0,
            retention: None,
            pack_source: None,
        };
        std::mem::replace(self, empty)
    }
    /// 同一原作业的同步有限scope。先原子锁定上界；成功或失败都只归还
    /// 尚未消费的余额，实际work/stage/resident及visit诊断始终留在原作业。
    #[cfg_attr(not(target_arch = "wasm32"), track_caller)]
    pub(crate) fn with_escrow<T>(
        &mut self,
        upper: BudgetAllowance,
        run: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let mut scoped = self
            .take_allowance(
                upper.visits,
                upper.logical_io,
                upper.work,
                upper.stage,
                upper.resident,
            )
            .map_err(|mut error| {
                error.message.insert_str(0, "synchronous domain escrow: ");
                error
            })?;
        scoped.phase = self.phase;
        let result = run(&mut scoped);
        let unused = scoped.remaining_allowance();
        require(
            unused.visits <= upper.visits
                && unused.logical_io <= upper.logical_io
                && unused.work <= upper.work
                && unused.stage <= upper.stage
                && unused.resident <= upper.resident,
            "escrow cannot introduce another budget",
        )?;
        let mut counters = [0; 8];
        for (index, count) in counters.iter_mut().enumerate() {
            *count = self.visit_attempts[index]
                .checked_add(scoped.visit_attempts[index])
                .ok_or_else(|| budget("escrow visit accounting"))?;
        }
        let charged = self
            .visit_charged
            .checked_add(scoped.visit_charged)
            .ok_or_else(|| budget("escrow charged accounting"))?;
        let remaining = self.remaining_allowance().checked_add(unused)?;
        // 记账错误优先返回，且不安装部分退款；正常路径保留callback原结果。
        self.visit_charged = charged;
        self.visit_attempts.copy_from_slice(&counters);
        self.visit_exhausted |= scoped.visit_exhausted;
        self.visits = remaining.visits;
        self.logical_io = remaining.logical_io;
        self.work = remaining.work;
        self.staged = remaining.stage;
        self.resident = remaining.resident;
        result
    }
    /// 两个已消费过的phase只补缺额，先原子锁定再转入；保留原phase的累计诊断。
    pub(crate) fn fund_pair(
        &mut self,
        first: &mut Self,
        first_need: BudgetAllowance,
        second: &mut Self,
        second_need: BudgetAllowance,
    ) -> Result<()> {
        let missing = |phase: &Self, need: BudgetAllowance| BudgetAllowance {
            visits: need.visits.saturating_sub(phase.visits),
            logical_io: need.logical_io.saturating_sub(phase.logical_io),
            work: need.work.saturating_sub(phase.work),
            stage: need.stage.saturating_sub(phase.staged),
            resident: need.resident.saturating_sub(phase.resident),
        };
        let (a, b) = self.take_pair(missing(first, first_need), missing(second, second_need))?;
        for (phase, extra) in [(first, a), (second, b)] {
            phase.visits += extra.visits;
            phase.logical_io += extra.logical_io;
            phase.work += extra.work;
            phase.staged += extra.staged;
            phase.resident += extra.resident;
        }
        Ok(())
    }
    /// 先核所有合计轴，再一次划拨。第二次切分由合计证明保证成功；没有退款路径。
    pub(crate) fn take_pair(
        &mut self,
        first: BudgetAllowance,
        second: BudgetAllowance,
    ) -> Result<(Self, Self)> {
        let total = first.checked_add(second)?;
        let mut combined = self.take_allowance(
            total.visits,
            total.logical_io,
            total.work,
            total.stage,
            total.resident,
        )?;
        let first = combined.take_allowance(
            first.visits,
            first.logical_io,
            first.work,
            first.stage,
            first.resident,
        )?;
        Ok((first, combined))
    }

    pub fn cold() -> Self {
        Self {
            phase: VisitPhase::Other,
            visit_attempts: [0; 8],
            visit_charged: 0,
            visit_exhausted: false,
            visits: 1_000_000,
            logical_io: 2 << 30,
            work: 64 << 30,
            staged: 8 << 30,
            resident: Self::COLD_RESIDENT_BYTES,
            retention: None,
            pack_source: None,
        }
    }
    pub fn hot() -> Self {
        Self {
            phase: VisitPhase::Other,
            visit_attempts: [0; 8],
            visit_charged: 0,
            visit_exhausted: false,
            visits: 256,
            logical_io: 64 << 20,
            work: Self::HOT_WORK_UNITS,
            staged: Self::HOT_STAGED_BYTES,
            resident: Self::HOT_RESIDENT_BYTES,
            retention: None,
            pack_source: None,
        }
    }
    fn take(axis: &mut u64, n: u64, label: &str) -> Result<()> {
        *axis = axis.checked_sub(n).ok_or_else(|| budget(label))?;
        Ok(())
    }
    pub(crate) fn phase(&mut self, phase: VisitPhase) {
        self.phase = phase;
    }
    #[cfg_attr(all(test, not(target_arch = "wasm32")), track_caller)]
    pub fn visit(&mut self) -> Result<()> {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if self.visits.checked_add(self.visit_charged) == Some(256)
            || self.visits.checked_add(self.visit_charged) == Some(1_000_000)
        {
            visit_trace::record(std::panic::Location::caller(), self.visits == 0);
        }
        let index = self.phase as usize;
        self.visit_attempts[index] = self.visit_attempts[index]
            .checked_add(1)
            .ok_or_else(|| budget("visit attribution overflow"))?;
        match Self::take(&mut self.visits, 1, "object visits / NeedsCold") {
            Ok(()) => {
                self.visit_charged = self
                    .visit_charged
                    .checked_add(1)
                    .ok_or_else(|| budget("visit attribution overflow"))?;
                Ok(())
            }
            Err(_) => {
                self.visit_exhausted = true;
                Err(budget(format!(
                    "object visits / NeedsCold; charged={}; failed_phase={:?}; attempts[Other,Domain,HistoryProjection,HistoryLedger,FactEncode,ResultIndex,StateIndex,WalIndex]={:?}",
                    self.visit_charged, self.phase, self.visit_attempts
                )))
            }
        }
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn trace_visits_for_test() -> visit_trace::Guard {
        visit_trace::begin()
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn visit_scope_for_test(label: &'static str) -> visit_trace::Scope {
        visit_trace::scope(label)
    }
    /// Borrow a bounded metadata slice from this SAME job budget. Unused
    /// escrow is returned; actually consumed visits/work/staging are never reset.
    pub(crate) fn maintenance_slice<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<(T, (u64, u64, u64))> {
        const V: u64 = MAINTENANCE_SLICE_VISITS;
        const W: u64 = MAINTENANCE_SLICE_WORK;
        const S: u64 = MAINTENANCE_SLICE_STAGE;
        if self.visits < V || self.work < W || self.staged < S {
            return Err(budget("maintenance job budget exhausted"));
        }
        self.visits -= V;
        self.work -= W;
        self.staged -= S;
        let mut slice = Self {
            phase: VisitPhase::WalIndex,
            visit_attempts: [0; 8],
            visit_charged: 0,
            visit_exhausted: false,
            visits: V,
            work: W,
            staged: S,
            logical_io: 0,
            resident: 0,
            retention: self.retention.clone(),
            pack_source: self.pack_source.clone(),
        };
        let result = run(&mut slice);
        let used = (V - slice.visits, W - slice.work, S - slice.staged);
        self.visits += slice.visits;
        self.work += slice.work;
        self.staged += slice.staged;
        self.visit_charged = self
            .visit_charged
            .checked_add(used.0)
            .ok_or_else(|| budget("maintenance visit accounting"))?;
        self.visit_attempts[VisitPhase::WalIndex as usize] = self.visit_attempts
            [VisitPhase::WalIndex as usize]
            .checked_add(slice.visit_attempts[VisitPhase::WalIndex as usize])
            .ok_or_else(|| budget("maintenance visit accounting"))?;
        result.map(|value| (value, used))
    }
    #[cfg_attr(not(target_arch = "wasm32"), track_caller)]
    pub(crate) fn take_allowance(
        &mut self,
        visits: u64,
        io: u64,
        work: u64,
        stage: u64,
        resident: u64,
    ) -> Result<Self> {
        if self.visits < visits
            || self.logical_io < io
            || self.work < work
            || self.staged < stage
            || self.resident < resident
        {
            #[cfg(not(target_arch = "wasm32"))]
            resident_trace::escrow_failure(
                self.phase,
                [visits, io, work, stage, resident],
                [
                    self.visits,
                    self.logical_io,
                    self.work,
                    self.staged,
                    self.resident,
                ],
                std::panic::Location::caller(),
            );
            return Err(budget(format!(
                "job phase escrow unavailable; phase={:?}; requested[visits,logical_io,work,stage,resident]={:?}; remaining[visits,logical_io,work,stage,resident]={:?}",
                self.phase,
                [visits, io, work, stage, resident],
                [
                    self.visits,
                    self.logical_io,
                    self.work,
                    self.staged,
                    self.resident
                ],
            )));
        }
        self.visits -= visits;
        self.logical_io -= io;
        self.work -= work;
        self.staged -= stage;
        self.resident -= resident;
        Ok(Self {
            phase: VisitPhase::Other,
            visit_attempts: [0; 8],
            visit_charged: 0,
            visit_exhausted: false,
            visits,
            logical_io: io,
            work,
            staged: stage,
            resident,
            retention: self.retention.clone(),
            pack_source: self.pack_source.clone(),
        })
    }
    pub(crate) fn require_projection_room(&self, visits: u64, work: u64, stage: u64) -> Result<()> {
        if self.visits < visits || self.work < work || self.staged < stage {
            Err(budget("closed projection reservation does not fit job"))
        } else {
            Ok(())
        }
    }
    /// Fund only a phase's missing allowance from the SAME owning job. This is
    /// a transfer of unspent escrow, never a refund/reset of consumed work.
    /// Check every axis before moving any so failed funding is atomic.
    pub(crate) fn fund_from(
        &mut self,
        owner: &mut Self,
        visits: u64,
        io: u64,
        work: u64,
        stage: u64,
        resident: u64,
    ) -> Result<()> {
        let extra = owner.take_allowance(
            visits.saturating_sub(self.visits),
            io.saturating_sub(self.logical_io),
            work.saturating_sub(self.work),
            stage.saturating_sub(self.staged),
            resident.saturating_sub(self.resident),
        )?;
        // Each sum is max(previous, requested), hence cannot overflow.
        self.visits += extra.visits;
        self.logical_io += extra.logical_io;
        self.work += extra.work;
        self.staged += extra.staged;
        self.resident += extra.resident;
        Ok(())
    }
    pub(crate) fn require_remaining(&self, io: u64, work: u64, stage: u64) -> Result<()> {
        if self.logical_io < io || self.work < work || self.staged < stage {
            Err(budget("publication control floor unavailable"))
        } else {
            Ok(())
        }
    }
    pub(crate) fn visit_exhausted(&self) -> bool {
        self.visit_exhausted
    }
    pub fn io(&mut self, n: u64) -> Result<()> {
        Self::take(&mut self.logical_io, n, "logical IO")
    }
    pub fn work(&mut self, n: u64) -> Result<()> {
        Self::take(&mut self.work, n, "object pass work")
    }
    #[cfg_attr(not(target_arch = "wasm32"), track_caller)]
    pub fn stage(&mut self, n: u64) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        resident_trace::record_stage(n, self.staged, std::panic::Location::caller());
        Self::take(&mut self.staged, n, "staging")
    }
    #[track_caller]
    pub fn resident(&mut self, n: u64) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        resident_trace::record(n, self.resident, std::panic::Location::caller());
        let remaining = self.resident;
        match Self::take(&mut self.resident, n, "decoded resident") {
            Ok(()) => Ok(()),
            Err(mut error) => {
                let caller = std::panic::Location::caller();
                error.message.push_str(&format!(
                    "; requested={n}; remaining={remaining}; caller={}:{}:{}",
                    caller.file(),
                    caller.line(),
                    caller.column(),
                ));
                Err(error)
            }
        }
    }
    pub(crate) fn note_decode<T>(&self, _role: Role, _bytes: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        resident_trace::record_decode(std::any::type_name::<T>(), _role, _bytes, self.resident);
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn trace_resident_for_test() -> resident_trace::Guard {
        resident_trace::begin()
    }
}
struct Count {
    count: u64,
    cap: u64,
}
impl Write for Count {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.count = self
            .count
            .checked_add(data.len() as u64)
            .filter(|n| *n <= self.cap)
            .ok_or_else(|| std::io::Error::other("bounded JSON bytes"))?;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Buffer {
    bytes: Vec<u8>,
    cap: usize,
}
impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.cap.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("bounded JSON changed"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Compare<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Write for Compare<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let end = self
            .at
            .checked_add(data.len())
            .ok_or_else(|| std::io::Error::other("JSON comparison"))?;
        if self.bytes.get(self.at..end) != Some(data) {
            return Err(std::io::Error::other("noncanonical object bytes"));
        }
        self.at = end;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn profile(role: Role) -> (u16, u64, usize) {
    if role == Role::Folders {
        // active+trash内部路径合计2048；最坏每墓碑单路径为12项语法，外壳26项。
        // trash对象/路径数组深5；路径1024 raw bytes允许最坏6倍JSON转义。
        return (
            5,
            12 * crate::PROJECT_FOLDERS_MAX_COUNT as u64 + 26,
            6 * crate::PROJECT_FOLDERS_MAX_PATH_BYTES,
        );
    }
    if role.cap() == CONTROL_BYTES {
        (32, 100_000, 4096)
    } else {
        (96, 16_000_000, role.cap() as usize)
    }
}
pub(crate) fn encode<T: Serialize + ?Sized>(
    value: &T,
    cap: u64,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    // 无角色的既有metadata/机械入口保持原Control约束。
    let limits = if cap == CONTROL_BYTES {
        (32, 100_000, 4096)
    } else {
        (96, 16_000_000, cap as usize)
    };
    encode_profile(value, cap, limits, b)
}

/// Count a payload before allocating either member of a bounded Diff pair.
pub(crate) fn measure_payload_for_role<T: Serialize + ?Sized>(
    value: &T,
    role: Role,
    cap: u64,
    b: &mut Budget,
) -> Result<u64> {
    require(
        role != Role::RawBody && cap > 0 && cap <= role.cap(),
        "typed payload size cap",
    )?;
    let limits = binary_limits(role);
    let native_work = crate::recovery_record_transport::audit_native_json(
        value,
        role.cap(),
        limits.depth,
        limits.items,
        b.work,
    )?;
    b.work(native_work)?;
    let mut count = Count {
        count: 0,
        cap: cap.min(b.work),
    };
    binary::write_payload(&mut count, value, limits).map_err(binary_error)?;
    b.work(count.count)?;
    Ok(count.count)
}
fn encode_profile<T: Serialize + ?Sized>(
    value: &T,
    cap: u64,
    (depth, items, string_bytes): (u16, u64, usize),
    b: &mut Budget,
) -> Result<Vec<u8>> {
    require(cap > 0 && cap <= 512 << 20, "JSON encode cap")?;
    let audit_work =
        crate::recovery_record_transport::audit_native_json(value, cap, depth, items, b.work)?;
    b.work(audit_work)?;
    let mut count = Count {
        count: 0,
        cap: cap.min(b.work),
    };
    serde_json::to_writer(&mut count, value).map_err(io)?;
    b.work(count.count)?;
    b.stage(count.count)?;
    b.work(count.count)?;
    let len = usize::try_from(count.count).map_err(|_| budget("allocation length"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| budget("JSON allocation"))?;
    let mut output = Buffer { bytes, cap: len };
    serde_json::to_writer(&mut output, value).map_err(io)?;
    require(output.bytes.len() == len, "unstable JSON serializer")?;
    let lexical_work = crate::history_payloads::preflight_transport_lexical_work(
        &output.bytes,
        crate::history_payloads::TransportJsonLimits {
            bytes: cap,
            depth,
            items,
            work: b.work.min(cap.saturating_add(items)),
            string_bytes,
        },
    )
    .map_err(io)?;
    b.work(lexical_work)?;
    Ok(output.bytes)
}
pub(crate) fn decode<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    let (depth, items, string_bytes) = profile(role);
    let lexical = crate::history_payloads::preflight_transport_lexical_work(
        bytes,
        crate::history_payloads::TransportJsonLimits {
            bytes: role.cap(),
            depth,
            items,
            work: b.work.min(role.cap().saturating_add(items)),
            string_bytes,
        },
    )
    .map_err(io)?;
    b.work(lexical)?;
    // Reserve each complete pass BEFORE typed parsing or comparison can
    // allocate/traverse. Lexical admission has already charged its own work.
    let parse_and_compare = (bytes.len() as u64)
        .checked_mul(2)
        .ok_or_else(|| budget("decode pass overflow"))?;
    b.work(parse_and_compare)?;
    b.note_decode::<T>(role, bytes.len() as u64);
    let decode_error = |mut error: crate::ProjectCommandError| {
        error.message.push_str(&format!(
            "; decode role={role:?}; type={}; bytes={}",
            std::any::type_name::<T>(),
            bytes.len(),
        ));
        error
    };
    b.resident(bytes.len() as u64).map_err(&decode_error)?;
    if role == Role::ImportProof {
        let native = (bytes.len() as u64)
            .checked_mul(32)
            .and_then(|n| n.checked_add(65536))
            .ok_or_else(|| budget("ImportProof decode native upper"))?;
        b.work(native)?;
        b.stage(native)?;
        b.resident(native).map_err(decode_error)?;
    }
    if role == Role::Folders || role == Role::ResourceArchive {
        // scanner严格返回bytes+items；按实际语法项在serde分配前预留typed节点。
        let actual_items = lexical
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| budget("folder lexical item count"))?;
        crate::history::reference_folders::reserve_decode_nodes(actual_items, b)?;
    }
    let value: T = serde_json::from_slice(bytes).map_err(io)?;
    let mut compare = Compare { bytes, at: 0 };
    serde_json::to_writer(&mut compare, &value).map_err(io)?;
    require(compare.at == bytes.len(), "noncanonical object suffix")?;
    Ok(value)
}

fn binary_limits(role: Role) -> binary::Limits {
    let (depth, items, string_bytes) = profile(role);
    // The fixed binary envelope occupies the old outer record level.
    binary::Limits {
        depth: depth - 1,
        items,
        string_bytes,
    }
}

fn binary_error(error: binary::Error) -> crate::ProjectCommandError {
    match error {
        error @ binary::Error::Limit(_) => budget(error.to_string()),
        error => io(error),
    }
}

pub(crate) fn encode_object<T: Serialize>(
    envelope: &Envelope<T>,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    let role = envelope.role;
    require(role != Role::RawBody, "raw body needs byte path")?;
    let cap = role.cap();
    let limits = binary_limits(role);
    let native_work = crate::recovery_record_transport::audit_native_json(
        envelope,
        cap,
        limits.depth + 1,
        limits.items,
        b.work,
    )?;
    b.work(native_work)?;
    let mut count = Count {
        count: 0,
        cap: cap.min(b.work),
    };
    binary::write_object(&mut count, envelope, limits).map_err(binary_error)?;
    b.work(count.count)?;
    b.stage(count.count)?;
    b.work(count.count)?;
    let len = usize::try_from(count.count).map_err(|_| budget("binary object length"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| budget("binary object allocation"))?;
    let mut output = Buffer { bytes, cap: len };
    binary::write_object(&mut output, envelope, limits).map_err(binary_error)?;
    require(output.bytes.len() == len, "unstable binary serializer")?;
    Ok(output.bytes)
}

pub(super) fn detect_object_role(bytes: &[u8], project: ProjectId) -> Result<Role> {
    if !bytes.starts_with(binary::MAGIC) {
        return Ok(Role::RawBody);
    }
    let (role, found_project) = binary::header(bytes).map_err(binary_error)?;
    require(
        found_project == project,
        "CAS envelope identity in retention inventory",
    )?;
    Ok(role)
}

#[cfg(test)]
pub(crate) fn decode_object_for_test<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    role: Role,
    budget: &mut Budget,
) -> Result<Envelope<T>> {
    let (_, project) = binary::header(bytes).map_err(binary_error)?;
    Ok(Envelope {
        role,
        project,
        version: VERSION,
        payload: decode_envelope(bytes, project, role, budget)?,
    })
}

#[cfg(test)]
pub(crate) fn encode_object_for_test<T: Serialize>(envelope: &Envelope<T>) -> Result<Vec<u8>> {
    // Crafts valid token streams even when the fixture intentionally exceeds
    // its role's normal admission limits.
    let mut bytes = Vec::new();
    binary::write_object(
        &mut bytes,
        envelope,
        binary::Limits {
            depth: 127,
            items: 16_000_000,
            string_bytes: DATA_BYTES as usize,
        },
    )
    .map_err(binary_error)?;
    Ok(bytes)
}

/// Read a bounded structural projection for fixture assertions. Production
/// consumers must verify references and decode the requested role's DTO.
#[cfg(any(test, feature = "packed-object-test-support"))]
#[doc(hidden)]
pub fn inspect_packed_object_for_test(bytes: &[u8]) -> Result<serde_json::Value> {
    require(bytes.len() <= 4 * 1024 * 1024, "QA object byte limit")?;
    let (role, project) = binary::header(bytes).map_err(binary_error)?;
    require(bytes.len() as u64 <= role.cap(), "QA object role cap")?;
    let mut limits = binary_limits(role);
    limits.items = limits.items.min(100_000);
    binary::scan_object(bytes, limits).map_err(binary_error)?;
    let payload: serde_json::Value = binary::read_payload(bytes).map_err(binary_error)?;
    serde_json::to_value(Envelope {
        role,
        project,
        version: VERSION,
        payload,
    })
    .map_err(io)
}

#[cfg(test)]
pub(crate) fn inspect_object<T: DeserializeOwned>(bytes: &[u8], role: Role) -> Result<Envelope<T>> {
    let (actual, project) = binary::header(bytes).map_err(binary_error)?;
    require(
        actual == role && bytes.len() as u64 <= role.cap(),
        "test envelope identity",
    )?;
    binary::scan_object(bytes, binary_limits(role)).map_err(binary_error)?;
    Ok(Envelope {
        role,
        project,
        version: VERSION,
        payload: binary::read_payload(bytes).map_err(binary_error)?,
    })
}

#[derive(Clone, Default)]
pub(crate) struct ObjectBatch {
    pub(crate) ledger_facts: Vec<(history_ledger::Key, history_ledger::Fact)>,
    pub objects: BTreeMap<BlobId, Arc<[u8]>>,
    pub refs: BTreeMap<(Role, BlobId), ObjectRef>,
    pub(super) index_nodes: Vec<(std::sync::Weak<super::index::Node>, ObjectRef)>,
    pub(super) history_nodes: Vec<(
        Arc<
            std::sync::Mutex<
                std::collections::HashMap<
                    db::operation_history::WeakHistoryNode<crate::ProjectChangeSet>,
                    ObjectRef,
                >,
            >,
        >,
        db::operation_history::WeakHistoryNode<crate::ProjectChangeSet>,
        ObjectRef,
    )>,
}

/// 只绑定这份不可变incoming Arc的本地byte/hash证明，不是CAS或传递语义信用。
/// Weak保留原分配身份：get_mut不能改它，make_mut换分配后旧证明即失效。
pub(crate) struct VerifiedBatch {
    source: std::sync::Weak<ObjectBatch>,
    project: ProjectId,
}
// Positions are the packed-format v1 role codes.
const BATCH_ROLES: [Role; 23] = [
    Role::RawBody,
    Role::Catalog,
    Role::Settings,
    Role::Folders,
    Role::ResourceArchive,
    Role::PublishedCommit,
    Role::Image,
    Role::IndexNode,
    Role::AuthorOwner,
    Role::SavedOwner,
    Role::HistoryEntry,
    Role::Effect,
    Role::Delta,
    Role::Diff,
    Role::Request,
    Role::ImportProof,
    Role::HistoryNode,
    Role::HistoryRoot,
    Role::TerminalResult,
    Role::StateRoot,
    Role::WalFrame,
    Role::Checkpoint,
    Role::PublicationPlan,
];
impl ObjectBatch {
    pub(crate) fn verify_immutable(
        source: &Arc<Self>,
        project: ProjectId,
        b: &mut Budget,
    ) -> Result<VerifiedBatch> {
        source.check_inventory(project, b)?;
        b.work(std::mem::size_of::<VerifiedBatch>() as u64)?;
        Ok(VerifiedBatch {
            source: Arc::downgrade(source),
            project,
        })
    }

    /// 仅用于原Runtime已接受的受控pending目标：其payload由put/memo/checked
    /// merge保持hash不变量。每次重核当前交叉身份/长度，incoming全hash只做一次。
    /// 任意外来batch仍须调用通用check_compatible，不能借此免掉坏payload检查。
    pub(crate) fn check_compatible_verified(
        &self,
        source: &Arc<Self>,
        verified: &VerifiedBatch,
        b: &mut Budget,
    ) -> Result<()> {
        b.work((2 * std::mem::size_of::<VerifiedBatch>()) as u64)?;
        require(
            verified.source.ptr_eq(&Arc::downgrade(source)),
            "verified incoming batch allocation changed",
        )?;
        self.check_target_header(Some(verified.project), b)?;
        source.check_layout(Some(verified.project), false, b)?;
        self.check_intersection(source, Some(verified.project), false, b)
    }

    /// 每次put/raw新增的固定交叉检查上界；旧同digest payload重hash另按字节计。
    pub(crate) fn insertion_work_upper() -> u64 {
        ((2 + BATCH_ROLES.len()) * std::mem::size_of::<ObjectRef>() + BATCH_ROLES.len()) as u64
    }

    /// 对incoming完整库存及其与旧目标交叉部分的只读上界；不扫描旧目标。
    pub(crate) fn compatibility_work_upper(refs: u64, objects: u64, bytes: u64) -> Result<u64> {
        let per_object = (64
            + BATCH_ROLES.len() * std::mem::size_of::<BlobId>()
            + BATCH_ROLES.len()
            + BATCH_ROLES.len() * std::mem::size_of::<ObjectRef>()) as u64;
        refs.checked_mul((2 * std::mem::size_of::<ObjectRef>()) as u64)
            .and_then(|n| n.checked_add(objects.checked_mul(per_object)?))
            .and_then(|n| n.checked_add(bytes.checked_mul(2)?))
            .and_then(|n| n.checked_add(std::mem::size_of::<ObjectRef>() as u64))
            .ok_or_else(|| budget("batch compatibility work upper"))
    }

    pub(crate) fn inventory_work_upper(refs: u64, objects: u64, bytes: u64) -> Result<u64> {
        let per_object = (64 + BATCH_ROLES.len() * std::mem::size_of::<BlobId>()) as u64;
        refs.checked_mul(std::mem::size_of::<ObjectRef>() as u64)
            .and_then(|n| n.checked_add(objects.checked_mul(per_object)?))
            .and_then(|n| n.checked_add(bytes))
            .ok_or_else(|| budget("batch inventory work upper"))
    }
    #[cfg(test)]
    pub(crate) fn index_node_count(&self) -> usize {
        self.index_nodes.len()
    }
    pub(crate) fn merge_charged(&mut self, other: &Self, b: &mut Budget) -> Result<()> {
        let legacy = (other.objects.len() as u64)
            .checked_mul(256)
            .and_then(|n| n.checked_add((other.refs.len() as u64).checked_mul(256)?))
            .and_then(|n| n.checked_add((other.ledger_facts.len() as u64).checked_mul(128)?))
            .ok_or_else(|| budget("projection metadata merge overflow"))?;
        let weight = super::retained_reservation::batch_retained_weight(other)?;
        let metadata = legacy.max(weight.metadata_bytes);
        b.work(metadata)?;
        b.stage(metadata)?;
        self.check_compatible(other, b)?;
        self.merge_verified(other.clone());
        Ok(())
    }

    /// 只读preflight；全部可能失败的身份/hash检查完成前不改任一目标容器。
    pub(crate) fn check_compatible(&self, other: &Self, b: &mut Budget) -> Result<()> {
        let project = self
            .refs
            .values()
            .next()
            .or_else(|| other.refs.values().next())
            .map(|reference| reference.project);
        self.check_target_header(project, b)?;
        other.check_layout(project, true, b)?;
        self.check_intersection(other, project, true, b)
    }

    fn check_target_header(&self, project: Option<ProjectId>, b: &mut Budget) -> Result<()> {
        // 目标由受控put/raw及此前成功的checked merge维持不变量。
        // 不重复遍历累计库存；只检查新输入及其与目标的真实交叉部分。
        if let Some(((role, digest), first)) = self.refs.first_key_value() {
            b.work(std::mem::size_of::<ObjectRef>() as u64)?;
            first.check(project.unwrap_or(first.project), *role)?;
            require(
                first.digest == *digest,
                "batch existing reference key conflict",
            )?;
        }
        Ok(())
    }

    fn check_intersection(
        &self,
        other: &Self,
        project: Option<ProjectId>,
        verify_existing_hash: bool,
        b: &mut Budget,
    ) -> Result<()> {
        for (key, incoming) in &other.refs {
            b.work(std::mem::size_of::<ObjectRef>() as u64)?;
            if let Some(payload) = self.objects.get(&incoming.digest) {
                require(
                    payload.len() as u64 == incoming.length,
                    "batch incoming reference/target payload length conflict",
                )?;
            }
            if let Some(previous) = self.refs.get(key) {
                require(
                    previous == incoming,
                    "batch existing full reference conflict",
                )?;
            }
        }
        for (digest, incoming) in &other.objects {
            self.check_payload_aliases(
                *digest,
                incoming.len() as u64,
                project.ok_or_else(|| invalid("batch incoming payload project"))?,
                b,
            )?;
            if let Some(previous) = self.objects.get(digest) {
                require(
                    previous.len() == incoming.len(),
                    "batch existing payload length conflict",
                )?;
                if verify_existing_hash && !Arc::ptr_eq(previous, incoming) {
                    b.work(previous.len() as u64)?;
                    require(
                        BlobId::for_bytes(previous) == *digest,
                        "batch existing payload hash conflict",
                    )?;
                }
            }
        }
        Ok(())
    }

    /// 封帧前核本batch库存；强闭包证明仍属于真实领域/loader消费者。
    pub(crate) fn check_inventory(&self, project: ProjectId, b: &mut Budget) -> Result<()> {
        self.check_layout(Some(project), true, b)
    }

    fn check_layout(
        &self,
        project: Option<ProjectId>,
        payload_hashes: bool,
        b: &mut Budget,
    ) -> Result<()> {
        let metadata = (self.refs.len() as u64)
            .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
            .and_then(|n| n.checked_add((self.objects.len() as u64).checked_mul(64)?))
            .ok_or_else(|| budget("batch compatibility metadata"))?;
        b.work(metadata)?;
        for ((role, digest), reference) in &self.refs {
            reference.check(
                project.ok_or_else(|| invalid("batch project missing"))?,
                *role,
            )?;
            require(reference.digest == *digest, "batch reference key conflict")?;
            if let Some(bytes) = self.objects.get(digest) {
                require(
                    bytes.len() as u64 == reference.length,
                    "batch payload/ref length conflict",
                )?;
            }
        }
        if !payload_hashes {
            return Ok(());
        }
        // role是封闭枚举；逐role精确key查找，避免每个payload扫描整份库存。
        for (digest, bytes) in &self.objects {
            b.work((BATCH_ROLES.len() * std::mem::size_of::<BlobId>()) as u64)?;
            require(
                BATCH_ROLES
                    .iter()
                    .any(|role| self.refs.contains_key(&(*role, *digest))),
                "batch owning payload has no typed reference",
            )?;
            b.work(bytes.len() as u64)?;
            require(
                BlobId::for_bytes(bytes) == *digest,
                "batch payload hash conflict",
            )?;
        }
        Ok(())
    }

    fn check_payload_aliases(
        &self,
        digest: BlobId,
        length: u64,
        project: ProjectId,
        b: &mut Budget,
    ) -> Result<()> {
        b.work(BATCH_ROLES.len() as u64)?;
        for role in BATCH_ROLES {
            if let Some(reference) = self.refs.get(&(role, digest)) {
                b.work(std::mem::size_of::<ObjectRef>() as u64)?;
                reference.check(project, role)?;
                require(
                    reference.digest == digest && reference.length == length,
                    "batch existing alias/payload binding conflict",
                )?;
            }
        }
        Ok(())
    }

    fn check_insert(&self, reference: &ObjectRef, bytes: &[u8], b: &mut Budget) -> Result<()> {
        reference.check(reference.project, reference.role)?;
        b.work((2 * std::mem::size_of::<ObjectRef>()) as u64)?;
        if let Some(first) = self.refs.values().next() {
            require(
                first.project == reference.project,
                "batch inserted project conflict",
            )?;
        }
        if let Some(previous) = self.refs.get(&(reference.role, reference.digest)) {
            require(
                previous == reference,
                "batch inserted full reference conflict",
            )?;
        }
        self.check_payload_aliases(reference.digest, reference.length, reference.project, b)?;
        require(
            bytes.len() as u64 == reference.length,
            "batch inserted payload length",
        )?;
        if let Some(previous) = self.objects.get(&reference.digest) {
            require(
                previous.len() == bytes.len(),
                "batch inserted existing payload length",
            )?;
            b.work(previous.len() as u64)?;
            require(
                BlobId::for_bytes(previous) == reference.digest,
                "batch inserted existing payload hash",
            )?;
        }
        Ok(())
    }
    pub fn raw(
        &mut self,
        project: ProjectId,
        bytes: Arc<[u8]>,
        b: &mut Budget,
    ) -> Result<ObjectRef> {
        require(
            !bytes.is_empty() && bytes.len() as u64 <= Role::RawBody.cap(),
            "raw body size",
        )?;
        b.work(bytes.len() as u64)?;
        let digest = BlobId::for_bytes(&bytes);
        if !self.objects.contains_key(&digest) {
            b.stage(bytes.len() as u64)?;
        }
        let length = bytes.len() as u64;
        let reference = ObjectRef {
            role: Role::RawBody,
            version: VERSION,
            project,
            digest,
            length,
        };
        self.check_insert(&reference, &bytes, b)?;
        self.objects.entry(digest).or_insert(bytes);
        self.refs
            .insert((reference.role, reference.digest), reference.clone());
        Ok(reference)
    }
    pub fn put<T: Serialize>(
        &mut self,
        project: ProjectId,
        role: Role,
        value: &T,
        b: &mut Budget,
    ) -> Result<ObjectRef> {
        require(role != Role::RawBody, "raw body needs byte path")?;
        let envelope = Envelope {
            role,
            version: VERSION,
            project,
            payload: value,
        };
        let bytes = encode_object(&envelope, b)?;
        b.work(bytes.len() as u64)?;
        let reference = ObjectRef {
            role,
            version: VERSION,
            project,
            digest: BlobId::for_bytes(&bytes),
            length: bytes.len() as u64,
        };
        self.check_insert(&reference, &bytes, b)?;
        self.objects
            .entry(reference.digest)
            .or_insert_with(|| Arc::from(bytes));
        self.refs
            .insert((reference.role, reference.digest), reference.clone());
        Ok(reference)
    }
    #[cfg(test)]
    pub async fn persist<S: AsyncStorage>(&self, storage: &S, b: &mut Budget) -> Result<()> {
        let publisher =
            crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
        for (digest, bytes) in &self.objects {
            b.visit()?;
            // Hash + existing-object comparison or write. These two byte
            // passes and the IO reservation are conservative admission bounds,
            // not measured backend IO (metadata may have backend-local costs).
            // A missing object is confirmed by write_atomic's completion
            // contract; an existing object still needs the publisher's full
            // length/byte verification before reuse.
            for _ in 0..2 {
                b.work(bytes.len() as u64)?;
            }
            b.io((bytes.len() as u64)
                .checked_mul(2)
                .ok_or_else(|| budget("write IO"))?)?;
            let context = OperationContext::default().with_budget(bytes.len() as u64);
            require(
                publisher
                    .store_resource_object_bounded(bytes, &context)
                    .await
                    .map_err(io)?
                    == *digest,
                "stored object digest",
            )?;
        }
        self.confirm_persisted_nodes()
    }
    pub(super) async fn persist_control_plan<S: AsyncStorage>(
        &self,
        storage: &S,
        plan: &ObjectRef,
        creation: bool,
        b: &mut Budget,
    ) -> Result<()> {
        plan.check(plan.project, Role::PublicationPlan)?;
        let bytes = self
            .objects
            .get(&plan.digest)
            .ok_or_else(|| invalid("missing prepared publication plan"))?;
        require(
            bytes.len() as u64 == plan.length,
            "publication plan logical length",
        )?;
        b.visit()?;
        b.io(2 * plan.length)?;
        b.work(2 * plan.length)?;
        let publisher =
            crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
        publisher
            .store_immutable_at(
                pack_store::plan_path(plan.digest, creation)?,
                bytes,
                &OperationContext::default().with_budget(plan.length),
            )
            .await
            .map_err(io)?;
        Ok(())
    }
    pub(super) fn confirm_persisted_nodes(&self) -> Result<()> {
        for (cache, node, reference) in &self.history_nodes {
            let mut nodes = cache
                .lock()
                .map_err(|_| invalid("history projection cache poisoned"))?;
            super::history::confirm_node(&mut nodes, node, reference);
        }
        for (node, reference) in &self.index_nodes {
            if let Some(node) = node.upgrade() {
                node.confirm(reference.clone());
            }
        }
        Ok(())
    }
}
pub(crate) async fn read_raw<S: AsyncStorage>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    read_raw_with_context(
        storage,
        reference,
        project,
        role,
        b,
        &OperationContext::default(),
    )
    .await
}

pub(super) async fn read_raw_with_pending<S: AsyncStorage>(
    storage: &S,
    pending: Option<&ObjectBatch>,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    let Some(bytes) = pending.and_then(|objects| objects.objects.get(&reference.digest)) else {
        return read_raw(storage, reference, project, role, b).await;
    };
    reference.check(project, role)?;
    b.visit()?;
    b.io(reference.length)?;
    b.stage(reference.length)?;
    b.work(reference.length)?;
    require(
        bytes.len() as u64 == reference.length && BlobId::for_bytes(bytes) == reference.digest,
        "pending object original byte identity",
    )?;
    if let Some(capture) = &b.retention {
        capture.record(reference)?;
    }
    Ok(bytes.to_vec())
}

pub(super) async fn read_with_pending<S: AsyncStorage, T: DeserializeOwned + Serialize>(
    storage: &S,
    pending: Option<&ObjectBatch>,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    require(
        role != Role::RawBody,
        "raw body cannot be decoded as typed envelope",
    )?;
    let bytes = read_raw_with_pending(storage, pending, reference, project, role, b).await?;
    decode_envelope(&bytes, project, role, b)
}

async fn read_raw_with_context<S: AsyncStorage>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    reference.check(project, role)?;
    context.check(reference.length).map_err(io)?;
    b.visit()?;
    b.io(reference.length)?;
    b.stage(reference.length)?;
    b.work(reference.length)?;
    let bounded = context.clone().with_budget(reference.length);
    let bytes = if role == Role::PublicationPlan {
        let path = pack_store::plan_path(reference.digest, false)?;
        #[cfg(test)]
        let path = match storage.metadata_async(&path).await {
            Err(StorageError::NotFound(_)) => {
                crate::publication::resource_object_path(reference.digest).map_err(io)?
            }
            _ => path,
        };
        read_loose_record(storage, &path, reference, &bounded).await?
    } else {
        match pack_source(storage, b).await? {
            PackSource::Published(reader) => {
                require(reader.project == project, "packed index project identity")?;
                let location = reader
                    .pages
                    .locate_with_context(storage, reader.root, reference.digest, b, context)
                    .await?
                    .ok_or_else(|| invalid("object digest missing from HEAD pack index"))?;
                require(
                    location.length == reference.length,
                    "packed object logical length",
                )?;
                pack_store::read_record(storage, location, reference.digest, &bounded).await?
            }
            #[cfg(test)]
            PackSource::Fixture => {
                let path =
                    crate::publication::resource_object_path(reference.digest).map_err(io)?;
                read_loose_record(storage, &path, reference, &bounded).await?
            }
        }
    };
    context.check(0).map_err(io)?;
    if let Some(capture) = &b.retention {
        capture.record(reference)?;
    }
    Ok(bytes)
}

async fn read_loose_record<S: AsyncStorage>(
    storage: &S,
    path: &VirtualPath,
    reference: &ObjectRef,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    let bytes = storage
        .read_if_length_matches_async(path, reference.length, context)
        .await
        .map_err(io)?
        .ok_or_else(|| invalid("CAS logical length"))?;
    require(
        bytes.len() as u64 == reference.length && BlobId::for_bytes(&bytes) == reference.digest,
        "CAS original byte identity",
    )?;
    Ok(bytes)
}

pub(super) async fn read_control_plan<S: AsyncStorage>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    creation: bool,
    b: &mut Budget,
) -> Result<PublicationPlan> {
    reference.check(project, Role::PublicationPlan)?;
    b.visit()?;
    b.io(reference.length)?;
    b.stage(reference.length)?;
    b.work(reference.length)?;
    let path = pack_store::plan_path(reference.digest, creation)?;
    #[cfg(test)]
    let path = match storage.metadata_async(&path).await {
        Err(StorageError::NotFound(_)) => {
            crate::publication::resource_object_path(reference.digest).map_err(io)?
        }
        _ => path,
    };
    let bytes = read_loose_record(
        storage,
        &path,
        reference,
        &OperationContext::default().with_budget(reference.length),
    )
    .await?;
    decode_envelope(&bytes, project, Role::PublicationPlan, b)
}

async fn pack_source<S: AsyncStorage>(storage: &S, b: &mut Budget) -> Result<PackSource> {
    if let Some(source) = &b.pack_source {
        return Ok(source.clone());
    }
    let Some(bytes) = head_bytes(storage).await? else {
        #[cfg(test)]
        {
            return Ok(PackSource::Fixture);
        }
        #[cfg(not(test))]
        return Err(invalid("packed object read without a published HEAD"));
    };
    b.io(bytes.len() as u64)?;
    let head: Head = decode(&bytes, Role::PublicationPlan, b)?;
    head.validate()?;
    b.bind_pack(&head)?;
    b.pack_source
        .clone()
        .ok_or_else(|| invalid("missing packed read source"))
}

pub(super) async fn object_length<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    role: Role,
    digest: BlobId,
    b: &mut Budget,
) -> Result<u64> {
    match pack_source(storage, b).await? {
        PackSource::Published(reader) => {
            require(reader.project == project, "packed index project identity")?;
            let location = reader
                .pages
                .locate(storage, reader.root, digest, b)
                .await?
                .ok_or_else(|| invalid("object digest missing from HEAD pack index"))?;
            require(location.length <= role.cap(), "packed object role length")?;
            Ok(location.length)
        }
        #[cfg(test)]
        PackSource::Fixture => {
            let path = crate::publication::resource_object_path(digest).map_err(io)?;
            let meta = storage.metadata_async(&path).await.map_err(io)?;
            require(
                !meta.is_directory && meta.len > 0 && meta.len <= role.cap(),
                "CAS object role length",
            )?;
            Ok(meta.len)
        }
    }
}

pub(crate) async fn read_packed_resource<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    digest: BlobId,
    length: u64,
    b: &mut Budget,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    let reference = ObjectRef {
        role: Role::RawBody,
        version: VERSION,
        project,
        digest,
        length,
    };
    read_raw_with_context(storage, &reference, project, Role::RawBody, b, context).await
}
pub(crate) async fn read<S: AsyncStorage, T: DeserializeOwned + Serialize>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    require(
        role != Role::RawBody,
        "raw body cannot be decoded as typed envelope",
    )?;
    let bytes = read_raw(storage, reference, project, role, b).await?;
    decode_envelope(&bytes, project, role, b)
}
/// 仅受控 reader 增加同步 decode 前后取消点，仍使用原 raw 读/hash 与同一 envelope 校验。
pub(crate) async fn read_with_context<S: AsyncStorage, T: DeserializeOwned + Serialize>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
    context: &OperationContext,
) -> Result<T> {
    context.check(0).map_err(io)?;
    require(
        role != Role::RawBody,
        "raw body cannot be decoded as typed envelope",
    )?;
    let bytes = read_raw_with_context(storage, reference, project, role, b, context).await?;
    let decoded = decode_envelope(&bytes, project, role, b);
    context.check(0).map_err(io)?;
    decoded
}
pub(super) fn decode_envelope<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    require(bytes.len() as u64 <= role.cap(), "typed envelope size")?;
    let (envelope_role, envelope_project) = binary::header(bytes).map_err(binary_error)?;
    require(
        envelope_role == role && envelope_project == project,
        "object envelope identity",
    )?;
    let limits = binary_limits(role);
    let length = bytes.len() as u64;
    b.work(length)?;
    let shape = binary::scan_object(bytes, limits).map_err(binary_error)?;
    let logical = length
        .checked_add(shape.decoded_text_extra)
        .ok_or_else(|| budget("binary decoded text size"))?;
    b.work(
        logical
            .checked_mul(2)
            .ok_or_else(|| budget("binary decode passes"))?,
    )?;
    b.note_decode::<Envelope<T>>(role, length);
    b.resident(logical)?;
    if role == Role::ImportProof {
        let native = logical
            .checked_mul(32)
            .and_then(|n| n.checked_add(65536))
            .ok_or_else(|| budget("ImportProof decode native upper"))?;
        b.work(native)?;
        b.stage(native)?;
        b.resident(native)?;
    }
    if role == Role::Folders || role == Role::ResourceArchive {
        crate::history::reference_folders::reserve_decode_nodes(shape.items, b)?;
    }
    if role == Role::Delta || role == Role::Diff || role == Role::Request {
        // Compact containers can allocate far more Value or tagged-enum
        // Content nodes than their wire length suggests.
        let values = shape
            .items
            .checked_mul(64)
            .ok_or_else(|| budget("dynamic object decode nodes"))?;
        b.stage(values)?;
        b.resident(values)?;
    }
    let payload: T = binary::read_payload(bytes).map_err(binary_error)?;
    let envelope = Envelope {
        role,
        version: VERSION,
        project,
        payload: &payload,
    };
    let mut compare = Compare { bytes, at: 0 };
    binary::write_object(&mut compare, &envelope, limits).map_err(binary_error)?;
    require(compare.at == bytes.len(), "noncanonical object suffix")?;
    Ok(payload)
}

pub(super) async fn head_bytes<S: AsyncStorage>(storage: &S) -> Result<Option<Vec<u8>>> {
    let path = VirtualPath::new(
        StorageScheme::Project,
        crate::publication::PROJECT_HEAD_PATH,
    )
    .map_err(io)?;
    match storage.metadata_async(&path).await {
        Err(StorageError::NotFound(_)) => Ok(None),
        Err(e) => Err(io(e)),
        Ok(m) => {
            require(!m.is_directory && m.len <= CONTROL_BYTES, "HEAD size")?;
            Ok(Some(
                storage
                    .read_async(
                        &path,
                        &OperationContext::default().with_budget(CONTROL_BYTES),
                    )
                    .await
                    .map_err(io)?,
            ))
        }
    }
}

/// Compare a freshly computed expected payload to an already original-byte
/// verified reference. Never use this as the identity of parsed input bytes.
pub(crate) fn expected_reference<T: Serialize>(
    project: ProjectId,
    role: Role,
    expected: &T,
    original: &ObjectRef,
    b: &mut Budget,
) -> Result<()> {
    original.check(project, role)?;
    let mut expected_objects = ObjectBatch::default();
    let reference = expected_objects.put(project, role, expected, b)?;
    require(reference == *original, "wire-exact expected object differs")
}

pub(crate) async fn verify_bootstrap<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    context: &OperationContext,
) -> Result<()> {
    verify_bootstrap_in(storage, project, context, None).await
}
pub(crate) async fn verify_bootstrap_with_budget<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    context: &OperationContext,
    budget: &mut Budget,
) -> Result<()> {
    verify_bootstrap_in(storage, project, context, Some(budget)).await
}
async fn verify_bootstrap_in<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    context: &OperationContext,
    budget: Option<&mut Budget>,
) -> Result<()> {
    let metered = budget.is_some();
    context.check(0).map_err(io)?;
    let path = VirtualPath::new(StorageScheme::Project, "project.json").map_err(io)?;
    let metadata = storage.metadata_async(&path).await.map_err(io)?;
    require(
        !metadata.is_directory && metadata.len <= 4096,
        "project bootstrap metadata",
    )?;
    let bytes = storage
        .read_async(&path, &context.clone().with_budget(4096))
        .await
        .map_err(io)?;
    if metered {
        context.check(0).map_err(io)?;
    }
    let expected = if let Some(budget) = budget {
        encode(&Bootstrap::new(project), CONTROL_BYTES, budget)?
    } else {
        encode(&Bootstrap::new(project), CONTROL_BYTES, &mut Budget::cold())?
    };
    if metered {
        context.check(0).map_err(io)?;
    }
    require(
        bytes == expected,
        "project bootstrap identity/source changed",
    )
}
impl ObjectBatch {
    pub(crate) fn merge(&mut self, other: Self, b: &mut Budget) -> Result<()> {
        self.check_compatible(&other, b)?;
        self.merge_verified(other);
        Ok(())
    }

    fn merge_verified(&mut self, other: Self) {
        self.ledger_facts.extend(other.ledger_facts);
        self.objects.extend(other.objects);
        self.refs.extend(other.refs);
        self.index_nodes.extend(other.index_nodes);
        self.history_nodes.extend(other.history_nodes);
    }
}

#[cfg(test)]
mod allowance_tests {
    use super::Budget;

    fn axes(b: &Budget) -> (u64, u64, u64, u64, u64) {
        (b.visits, b.logical_io, b.work, b.staged, b.resident)
    }
    fn total(a: &Budget, b: &Budget) -> (u64, u64, u64, u64, u64) {
        (
            a.visits + b.visits,
            a.logical_io + b.logical_io,
            a.work + b.work,
            a.staged + b.staged,
            a.resident + b.resident,
        )
    }

    #[test]
    fn original_job_phase_funding_preserves_cumulative_consumption_on_all_axes() {
        let mut owner = Budget::hot().take_allowance(10, 10, 10, 10, 10).unwrap();
        let mut phase = owner.take_allowance(5, 5, 5, 5, 5).unwrap();
        phase.visit().unwrap();
        phase.visit().unwrap();
        phase.io(2).unwrap();
        phase.work(3).unwrap();
        phase.stage(1).unwrap();
        phase.resident(4).unwrap();
        let remaining = total(&owner, &phase);
        assert_eq!(remaining, (8, 8, 7, 9, 6));
        phase.fund_from(&mut owner, 5, 5, 5, 5, 5).unwrap();
        assert_eq!(axes(&phase), (5, 5, 5, 5, 5));
        assert_eq!(total(&owner, &phase), remaining);
        // Funding an already sufficient phase cannot charge/refund any axis.
        let before = (axes(&owner), axes(&phase));
        phase.fund_from(&mut owner, 5, 5, 5, 5, 5).unwrap();
        assert_eq!((axes(&owner), axes(&phase)), before);
        phase.io(4).unwrap();
        let before = (axes(&owner), axes(&phase));
        assert!(phase.fund_from(&mut owner, 5, 5, 6, 5, 5).is_err());
        assert_eq!((axes(&owner), axes(&phase)), before);
    }

    #[test]
    fn repeated_original_plan_queries_exhaust_the_one_owner_without_budget_reset() {
        let mut owner = Budget::hot().take_allowance(0, 10, 10, 10, 0).unwrap();
        let mut phase = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
        for expected in [6, 2] {
            phase.fund_from(&mut owner, 0, 4, 4, 2, 0).unwrap();
            phase.io(4).unwrap();
            phase.work(4).unwrap();
            phase.stage(2).unwrap();
            assert_eq!(total(&owner, &phase).1, expected);
        }
        let before = (axes(&owner), axes(&phase));
        assert!(phase.fund_from(&mut owner, 0, 4, 4, 2, 0).is_err());
        assert_eq!((axes(&owner), axes(&phase)), before);
    }
}
