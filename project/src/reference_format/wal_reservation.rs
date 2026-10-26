//! Accepted-prefix reservation, not an exact dedup ledger or durable fact.
//! The complete typed-ref list and owning resident bytes are separate axes.
use super::*;
use std::sync::Arc;
#[derive(Clone)]
pub(crate) struct WalReservation {
    pub sequence: u64,
    pub logical: u64,
    /// Encoded owning buffers; independent of full typed-ref logical bytes.
    pub resident: u64,
    /// Direct retained metadata model, including this ticket's queue node.
    /// External author roots and shared projection-cache tables are excluded.
    pub metadata: u64,
    pub refs: Arc<[ObjectRef]>,
    pub state: ObjectRef,
    pub frame: ObjectRef,
    pub cursor: crate::ProjectEditCursor,
    pub objects: Arc<ObjectBatch>,
}
impl WalReservation {
    pub(crate) fn from_batch(
        project: db::ProjectId,
        sequence: u64,
        objects: &ObjectBatch,
        state: ObjectRef,
        frame: ObjectRef,
        cursor: crate::ProjectEditCursor,
        b: &mut Budget,
    ) -> Result<Self> {
        // refs is keyed by role/hash in the controlled batch. Check the full
        // identity, including the final frame, rather than summing owned bytes.
        require(objects.refs.len() <= 513, "reservation frame ref fanout")?;
        let mut logical = 0u64;
        for ((role, digest), reference) in &objects.refs {
            reference.check(project, *role)?;
            require(reference.digest == *digest, "reservation exact ref key")?;
            b.work(std::mem::size_of::<ObjectRef>() as u64)?;
            logical = logical
                .checked_add(reference.length)
                .ok_or_else(|| budget("WAL reservation overflow"))?;
            if let Some(bytes) = objects.objects.get(digest) {
                require(
                    bytes.len() as u64 == reference.length,
                    "reservation owning length conflict",
                )?;
            }
        }
        let weight = retained_reservation::batch_retained_weight(objects)?;
        let refs_bytes = (objects.refs.len() as u64)
            .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
            .ok_or_else(|| budget("reservation ref staging"))?;
        let batch_arc = arc_overhead::<ObjectBatch>()?;
        let refs_arc = arc_overhead::<ObjectRef>()?;
        let node_arc = arc_overhead::<Node>()?;
        // The batch helper includes its inline header. These are the excluded
        // outer Arc controls, owned ref slice, and the actual inline queue node.
        // Unknown allocation sharing is conservatively charged per ticket.
        let metadata = weight
            .metadata_bytes
            .checked_add(batch_arc)
            .and_then(|n| n.checked_add(refs_bytes))
            .and_then(|n| n.checked_add(std::mem::size_of::<Node>() as u64))
            .and_then(|n| n.checked_add(refs_arc))
            .and_then(|n| n.checked_add(node_arc))
            .ok_or_else(|| budget("reservation allocation overflow"))?;
        let retained = weight
            .payload_bytes
            .checked_add(metadata)
            .ok_or_else(|| budget("reservation retained overflow"))?;
        if retained > 64 << 20 {
            return Err(budget("single pending ticket retained capacity"));
        }
        // Reserve BEFORE cloning containers or constructing the Arc allocations.
        // The temporary Vec used to form the ref slice also has bounded staging.
        b.work(metadata)?;
        b.stage(
            metadata
                .checked_add(refs_bytes)
                .ok_or_else(|| budget("reservation staging"))?,
        )?;
        b.resident(retained)?;
        state.check(project, Role::StateRoot)?;
        frame.check(project, Role::WalFrame)?;
        require(
            objects.refs.get(&(frame.role, frame.digest)) == Some(&frame),
            "reservation includes actual frame",
        )?;
        Ok(Self {
            state,
            frame,
            cursor,
            objects: Arc::new(objects.clone()),
            sequence,
            logical,
            resident: weight.payload_bytes,
            metadata,
            refs: objects.refs.values().cloned().collect::<Vec<_>>().into(),
        })
    }
}
/// Same conservative control/alignment/slack policy as the batch component;
/// no allocator usable-size or Session RSS claim is made.
fn arc_overhead<T>() -> Result<u64> {
    (2 * std::mem::size_of::<std::sync::atomic::AtomicUsize>() as u64)
        .checked_add((std::mem::align_of::<T>() - 1) as u64)
        .and_then(|n| n.checked_add(4 * std::mem::size_of::<usize>() as u64))
        .ok_or_else(|| budget("reservation Arc overhead"))
}
#[derive(Clone, Default)]
pub(crate) struct PendingReservations {
    head: Option<Arc<Node>>,
    pub count: u64,
    pub logical: u64,
    pub resident: u64,
    pub metadata: u64,
}
struct Node {
    value: WalReservation,
    previous: Option<Arc<Node>>,
    count: u64,
    logical: u64,
    resident: u64,
    metadata: u64,
}
impl PendingReservations {
    pub(crate) fn append(&self, value: WalReservation) -> Result<Self> {
        require(
            self.head
                .as_ref()
                .is_none_or(|n| n.value.sequence.checked_add(1) == Some(value.sequence)),
            "reservation sequence continuity",
        )?;
        let count = self
            .count
            .checked_add(1)
            .ok_or_else(|| budget("reservation count"))?;
        let logical = self
            .logical
            .checked_add(value.logical)
            .ok_or_else(|| budget("reservation logical"))?;
        let resident = self
            .resident
            .checked_add(value.resident)
            .ok_or_else(|| budget("reservation resident"))?;
        let metadata = self
            .metadata
            .checked_add(value.metadata)
            .ok_or_else(|| budget("reservation metadata"))?;
        let retained = resident
            .checked_add(metadata)
            .ok_or_else(|| budget("reservation retained"))?;
        require(
            count <= 256 && logical <= 64 << 20 && retained <= 64 << 20,
            "pending reservation cap",
        )?;
        Ok(Self {
            head: Some(Arc::new(Node {
                value,
                previous: self.head.clone(),
                count,
                logical,
                resident,
                metadata,
            })),
            count,
            logical,
            resident,
            metadata,
        })
    }
    pub(crate) fn last(&self) -> Option<&WalReservation> {
        self.head.as_ref().map(|n| &n.value)
    }
    /// At most 513 references in one ordinary worker prefix. A single frame
    /// can itself contain 512 new refs plus its own frame ref.
    pub(crate) fn freeze_prefix(&self, all: bool, through: u64) -> Result<Self> {
        if all {
            require(
                self.last().is_none_or(|last| last.sequence <= through),
                "coverage requires the whole pending prefix",
            )?;
            return Ok(self.clone());
        }
        let mut nodes = Vec::new();
        let mut at = self.head.as_ref();
        while let Some(node) = at {
            require(nodes.len() < 256, "reservation prefix bound")?;
            nodes.push(node.clone());
            at = node.previous.as_ref();
        }
        let mut refs = 0usize;
        let mut chosen = None;
        for node in nodes.into_iter().rev() {
            if node.value.sequence > through {
                break;
            }
            let next = refs
                .checked_add(node.value.refs.len())
                .ok_or_else(|| budget("worker ref batch"))?;
            if refs > 0 && next > 513 {
                break;
            }
            refs = next;
            chosen = Some(node);
        }
        Ok(chosen.map_or_else(Self::default, |n| Self {
            count: n.count,
            logical: n.logical,
            resident: n.resident,
            metadata: n.metadata,
            head: Some(n),
        }))
    }
    pub(crate) fn ordered(&self, b: &mut Budget) -> Result<Vec<WalReservation>> {
        require(self.count <= 256, "reservation queue bound")?;
        b.work(
            self.count
                .checked_mul(std::mem::size_of::<WalReservation>() as u64)
                .ok_or_else(|| budget("reservation queue work"))?,
        )?;
        b.stage(
            self.count
                .checked_mul(std::mem::size_of::<WalReservation>() as u64)
                .ok_or_else(|| budget("reservation queue staging"))?,
        )?;
        let mut values = Vec::with_capacity(self.count as usize);
        let mut at = self.head.as_ref();
        while let Some(node) = at {
            require(values.len() < 256, "reservation linked bound")?;
            values.push(node.value.clone());
            at = node.previous.as_ref();
        }
        require(values.len() as u64 == self.count, "reservation exact count")?;
        values.reverse();
        Ok(values)
    }
    /// Candidate-only prefix retirement; keep all later accepted tickets.
    pub(crate) fn retire_prefix(&self, prefix: &Self, b: &mut Budget) -> Result<Self> {
        let Some(expected) = prefix.head.as_ref() else {
            require(prefix.count == 0, "reservation empty prefix")?;
            return Ok(self.clone());
        };
        let mut at = self.head.as_ref();
        let mut tail = Vec::new();
        b.stage(
            self.count
                .checked_mul(std::mem::size_of::<WalReservation>() as u64)
                .ok_or_else(|| budget("reservation tail staging"))?,
        )?;
        while let Some(node) = at {
            b.work(std::mem::size_of::<WalReservation>() as u64)?;
            if node.value.sequence == expected.value.sequence {
                require(
                    Arc::ptr_eq(node, expected),
                    "reservation original frozen prefix",
                )?;
                let mut next = Self::default();
                for value in tail.into_iter().rev() {
                    next = next.append(value)?;
                }
                require(
                    next.count.checked_add(prefix.count) == Some(self.count)
                        && next.logical.checked_add(prefix.logical) == Some(self.logical)
                        && next.resident.checked_add(prefix.resident) == Some(self.resident)
                        && next.metadata.checked_add(prefix.metadata) == Some(self.metadata),
                    // Metadata retires with exactly the same owning ordinal
                    // prefix, never because a digest happened to be written.
                    "reservation prefix accounting",
                )?;
                return Ok(next);
            }
            require(
                node.value.sequence > expected.value.sequence && tail.len() < 256,
                "reservation prefix source changed",
            )?;
            tail.push(node.value.clone());
            at = node.previous.as_ref();
        }
        Err(invalid("reservation frozen prefix no longer present"))
    }
}
