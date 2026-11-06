//! Owned typed任务的有限物理来源观察；只认同一lane已确认ACK/精确在途plan。
//! 不授CAS存在、作者正文、权限或发布信用；弱注册不延长writer生命周期。
use super::*;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use std::sync::{Arc, Mutex, Weak};
const MAX_OBSERVERS: usize = 256;

pub(crate) struct ReadLineage {
    live: LiveSource,
    lane: Weak<Mutex<flush::Lane>>,
    state: Mutex<LineageState>,
}
struct LineageState {
    heads: Vec<Arc<[u8]>>,
    slots: usize,
    head_upper: u64,
    stale: bool,
}
#[derive(Clone)]
pub(crate) struct PhysicalReadCapture(Arc<ReadLineage>);
pub(crate) struct PhysicalReadObservation {
    capture: PhysicalReadCapture,
    bytes: Vec<u8>,
    owned_transition_at_read: bool,
}
impl Runtime {
    pub(crate) fn capture_physical_read(&self, b: &mut Budget) -> Result<PhysicalReadCapture> {
        self.capture_physical_read_inner(b, false)?
            .ok_or_else(|| invalid("required physical read capture unavailable"))
    }
    /// Optional native preparation eligibility. Capacity is tested under the
    /// same lane lock and before any charge/allocation; no observation is
    /// installed when the caller must retain its original full-source path.
    pub(crate) fn try_capture_physical_read(
        &self,
        b: &mut Budget,
    ) -> Result<Option<PhysicalReadCapture>> {
        self.capture_physical_read_inner(b, true)
    }
    fn capture_physical_read_inner(
        &self,
        b: &mut Budget,
        optional: bool,
    ) -> Result<Option<PhysicalReadCapture>> {
        let mut lane = self
            .lane
            .lock()
            .map_err(|_| invalid("read source lane poisoned"))?;
        if optional && lane.uncertain() {
            return Ok(None);
        }
        require(!lane.uncertain(), "read source publication Unknown")?;
        lane.read_lineages.retain(|weak| weak.strong_count() > 0);
        if optional && lane.read_lineages.len() >= MAX_OBSERVERS {
            return Ok(None);
        }
        require(
            lane.read_lineages.len() < MAX_OBSERVERS,
            "physical read observer bound",
        )?;
        // 有限观察窗，不声称系统无法反复zero-prefix CP。超窗标stale，不能截断后accept。
        let slots = usize::try_from(self.pending_count)
            .map_err(|_| budget("read alias pending count"))?
            .checked_add(usize::from(lane.has_recovery_flight()))
            .and_then(|n| n.checked_add(2))
            .ok_or_else(|| budget("read alias slots"))?;
        if optional && slots > 260 {
            return Ok(None);
        }
        require(slots <= 260, "read alias original pending window")?;
        let head_upper = self.control_reservation.head;
        if optional && self.head.bytes.len() as u64 > head_upper {
            return Ok(None);
        }
        require(
            self.head.bytes.len() as u64 <= head_upper,
            "read captured HEAD upper",
        )?;
        let registry = (lane.read_lineages.len() as u64)
            .checked_add(1)
            .and_then(|n| n.checked_mul(2 * std::mem::size_of::<Weak<ReadLineage>>() as u64))
            .ok_or_else(|| budget("read registry growth"))?;
        let metadata = (std::mem::size_of::<ReadLineage>() as u64)
            .checked_add(4 * std::mem::size_of::<usize>() as u64)
            .and_then(|n| n.checked_add((2 * slots * std::mem::size_of::<Arc<[u8]>>()) as u64))
            .and_then(|n| n.checked_add(registry))
            .and_then(|n| n.checked_add(1024))
            .ok_or_else(|| budget("read observer metadata"))?;
        // 每个未来共享Arc payload的保留归属也显式覆盖strong/weak头与对齐，
        // 不挪用已用于Vec spare capacity的预算。
        let head_allocation = head_upper
            .checked_add(2 * std::mem::size_of::<usize>() as u64)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| budget("read HEAD Arc layout"))?;
        let upper = (slots as u64)
            .checked_mul(head_allocation)
            .and_then(|n| n.checked_add(metadata))
            .ok_or_else(|| budget("read retained alias heads"))?;
        // observe/complete各一次有限heads字节搜索，加ACK tail/source与
        // 完成端tail/current比较，均不能暗靠memcmp提早退出获得费用信用。
        b.work(
            upper
                .checked_mul(4)
                .ok_or_else(|| budget("read alias comparison work"))?,
        )?;
        b.stage(upper)?;
        b.resident(upper)?;
        let mut heads = Vec::new();
        heads
            .try_reserve_exact(slots)
            .map_err(|_| budget("read alias allocation"))?;
        require(heads.capacity() <= 2 * slots, "read alias capacity")?;
        heads.push(self.head.bytes.clone());
        lane.read_lineages
            .try_reserve(1)
            .map_err(|_| budget("read registry allocation"))?;
        require(
            lane.read_lineages.capacity() <= 2 * MAX_OBSERVERS,
            "read registry capacity",
        )?;
        let capture = PhysicalReadCapture(Arc::new(ReadLineage {
            live: self.live_source(),
            lane: Arc::downgrade(&self.lane),
            state: Mutex::new(LineageState {
                heads,
                slots,
                head_upper,
                stale: false,
            }),
        }));
        lane.read_lineages.push(Arc::downgrade(&capture.0));
        Ok(Some(capture))
    }
}
impl flush::Lane {
    /// 只从原成功ACK尾部调用；source/final已按同一Flight和writer校验。
    pub(crate) fn confirm_read_lineages(
        &mut self,
        source: &Arc<[u8]>,
        confirmed: &Arc<[u8]>,
        ordinal: u64,
    ) {
        self.read_lineages.retain(|weak| {
            let Some(lineage) = weak.upgrade() else {
                return false;
            };
            if let Ok(mut state) = lineage.state.lock() {
                if state.stale {
                    return true;
                }
                if lineage.live.ordinal() != ordinal
                    || state
                        .heads
                        .last()
                        .is_none_or(|head| head.as_ref() != source.as_ref())
                    || confirmed.len() as u64 > state.head_upper
                    || state.heads.len() >= state.slots
                {
                    state.stale = true;
                } else {
                    // Vec容量已在capture预收；仅Clone已确认的同一Arc payload。
                    state.heads.push(confirmed.clone());
                }
            }
            true
        });
    }
}
impl PhysicalReadCapture {
    pub(crate) async fn observe<S: AsyncStorage>(
        &self,
        storage: &S,
        b: &mut Budget,
    ) -> Result<PhysicalReadObservation> {
        let head_upper = {
            self.0
                .state
                .lock()
                .map_err(|_| invalid("read observer poisoned"))?
                .head_upper
        };
        let context = OperationContext::default();
        b.io(4096)?;
        b.work(4096)?;
        b.stage(4096)?;
        codec::verify_bootstrap_with_budget(storage, self.0.live.project(), &context, b).await?;
        let path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .map_err(io)?;
        let metadata = storage.metadata_async(&path).await.map_err(io)?;
        require(
            !metadata.is_directory && metadata.len > 0 && metadata.len <= head_upper,
            "typed read HEAD bound",
        )?;
        let upper = head_upper
            .checked_mul(3)
            .and_then(|n| n.checked_add(256))
            .ok_or_else(|| budget("typed read HEAD buffers"))?;
        b.io(metadata.len)?;
        b.work(upper)?;
        b.stage(upper)?;
        b.resident(upper)?;
        let bytes = storage
            .read_async(&path, &context.with_budget(head_upper))
            .await
            .map_err(io)?;
        require(
            bytes.len() as u64 == metadata.len && bytes.capacity() as u64 <= upper,
            "typed read HEAD actual buffer",
        )?;
        let owner = self
            .0
            .lane
            .upgrade()
            .ok_or_else(|| invalid("typed read lane retired"))?;
        // 读完成后才锁；ACK与reader均遵循lane→observer顺序，不跨await持锁。
        let lane = owner
            .lock()
            .map_err(|_| invalid("typed read lane poisoned"))?;
        require(!lane.uncertain(), "typed read publication Unknown")?;
        let state = self
            .0
            .state
            .lock()
            .map_err(|_| invalid("typed read observer poisoned"))?;
        require(!state.stale, "typed read observation window retired")?;
        let confirmed = state
            .heads
            .iter()
            .any(|head| head.as_ref() == bytes.as_slice());
        let owned = if confirmed {
            false
        } else {
            lane.owns_transition(
                state
                    .heads
                    .last()
                    .ok_or_else(|| invalid("read source tail absent"))?,
                &bytes,
            )?
        };
        require(
            confirmed || owned,
            "typed read HEAD is not an exact owned source",
        )?;
        Ok(PhysicalReadObservation {
            capture: self.clone(),
            bytes,
            owned_transition_at_read: owned,
        })
    }
}
impl PhysicalReadObservation {
    pub(crate) fn validate(&self, runtime: &Runtime) -> Result<()> {
        require(
            self.capture.0.live == runtime.live_source()
                && self.capture.0.lane.ptr_eq(&Arc::downgrade(&runtime.lane)),
            "typed read live source changed",
        )?;
        let lane = runtime
            .lane
            .lock()
            .map_err(|_| invalid("typed read completion lane poisoned"))?;
        require(!lane.uncertain(), "typed read completion Unknown")?;
        let state = self
            .capture
            .0
            .state
            .lock()
            .map_err(|_| invalid("typed read completion observer poisoned"))?;
        require(
            !state.stale
                && state
                    .heads
                    .last()
                    .is_some_and(|head| head.as_ref() == runtime.head.bytes.as_ref()),
            "typed read completion exact ACK lineage changed",
        )?;
        require(
            self.owned_transition_at_read
                || state
                    .heads
                    .iter()
                    .any(|head| head.as_ref() == self.bytes.as_slice()),
            "typed read observation has no exact source fact",
        )
    }
}
