//! Opaque, owner-qualified immutable bytes. Runtime installs one issuer per Run.
//!
//! An external issuer cannot forge the installed authority: validation compares
//! the actual authority allocation as well as the complete OwnerHandle.
use crate::{OwnerHandle, RunId};
use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BytesLimits {
    pub block_bytes: usize,
    pub resident_bytes: usize,
    pub staging_bytes: usize,
    pub peak_bytes: usize,
    pub objects: usize,
    pub pins: usize,
}
impl Default for BytesLimits {
    fn default() -> Self {
        Self {
            block_bytes: 8 * 1024 * 1024,
            resident_bytes: 32 * 1024 * 1024,
            staging_bytes: 32 * 1024 * 1024,
            peak_bytes: 64 * 1024 * 1024,
            objects: 4096,
            pins: 4096,
        }
    }
}
impl BytesLimits {
    /// Configuration may tighten the supported profile, never remove a hard cap.
    pub fn validate(self) -> Result<(), BytesError> {
        let hard = Self::default();
        if self.block_bytes == 0
            || self.block_bytes > hard.block_bytes
            || self.resident_bytes == 0
            || self.resident_bytes > hard.resident_bytes
            || self.staging_bytes == 0
            || self.staging_bytes > hard.staging_bytes
            || self.peak_bytes < AUTHORITY_METADATA
            || self.peak_bytes > hard.peak_bytes
            || self.objects == 0
            || self.objects > hard.objects
            || self.pins == 0
            || self.pins > hard.pins
        {
            return Err(BytesError::InvalidLimits);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BytesStats {
    pub resident_bytes: usize,
    pub staging_bytes: usize,
    pub copy_bytes: usize,
    /// Conservative owned object/domain/guard metadata reservation.
    pub metadata_bytes: usize,
    pub copies: usize,
    /// Physical backing retained by pins, per pin (a subset of resident_bytes).
    pub pinned_bytes: usize,
    /// Resident allocations plus reserved staging objects.
    pub objects: usize,
    /// Existing handle slots; payload is charged once independently of aliases.
    pub leases: usize,
    pub pins: usize,
    pub current_peak_bytes: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BytesError {
    InvalidLimits,
    ForeignAuthority,
    InvalidOwner,
    Retired,
    Unsealed,
    Limit(&'static str),
    Allocation,
}
impl fmt::Display for BytesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bytes: {self:?}")
    }
}
impl std::error::Error for BytesError {}
const AUTHORITY_METADATA: usize = 256;
const OBJECT_METADATA: usize = 128;
const OWNER_METADATA: usize = 128;
const PIN_METADATA: usize = 32;
const COPY_METADATA: usize = 64;
struct State {
    active: bool,
    owners: BTreeMap<OwnerHandle, bool>,
    stats: BytesStats,
}
struct Authority {
    run: RunId,
    limits: BytesLimits,
    state: Mutex<State>,
}
impl Authority {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn owner(&self, s: &State, owner: OwnerHandle) -> Result<(), BytesError> {
        if owner.run != self.run {
            return Err(BytesError::InvalidOwner);
        }
        if !s.active {
            return Err(BytesError::Retired);
        }
        match s.owners.get(&owner) {
            Some(true) => Ok(()),
            Some(false) => Err(BytesError::Retired),
            None => Err(BytesError::InvalidOwner),
        }
    }
    fn peak(&self, s: &State, extra: usize) -> Result<usize, BytesError> {
        s.stats
            .resident_bytes
            .checked_add(s.stats.staging_bytes)
            .and_then(|n| n.checked_add(s.stats.copy_bytes))
            .and_then(|n| n.checked_add(s.stats.metadata_bytes))
            .and_then(|n| n.checked_add(extra))
            .filter(|n| *n <= self.limits.peak_bytes)
            .ok_or(BytesError::Limit("peak"))
    }
}
/// Concrete issuer, deliberately not Clone. Only the owning RunSession installs it.
pub struct BytesIssuer {
    authority: Arc<Authority>,
}
impl fmt::Debug for BytesIssuer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesIssuer")
            .field("run", &self.authority.run)
            .field("stats", &self.stats())
            .finish()
    }
}
impl BytesIssuer {
    pub fn new(run: RunId, limits: BytesLimits) -> Result<Self, BytesError> {
        limits.validate()?;
        Ok(Self {
            authority: Arc::new(Authority {
                run,
                limits,
                state: Mutex::new(State {
                    active: true,
                    owners: BTreeMap::new(),
                    stats: BytesStats {
                        metadata_bytes: AUTHORITY_METADATA,
                        current_peak_bytes: AUTHORITY_METADATA,
                        ..BytesStats::default()
                    },
                }),
            }),
        })
    }
    pub fn limits(&self) -> BytesLimits {
        self.authority.limits
    }
    pub fn stats(&self) -> BytesStats {
        self.authority.lock().stats
    }
    pub fn register_owner(&self, owner: OwnerHandle) -> Result<(), BytesError> {
        let mut s = self.authority.lock();
        if owner.run != self.authority.run {
            return Err(BytesError::InvalidOwner);
        }
        if !s.active {
            return Err(BytesError::Retired);
        }
        if matches!(s.owners.get(&owner), Some(false)) {
            return Err(BytesError::Retired);
        }
        // Bound even tombstones: an old exact identity can never be reactivated.
        if !s.owners.contains_key(&owner) && s.owners.len() >= self.authority.limits.objects {
            return Err(BytesError::Limit("owner domains"));
        }
        if !s.owners.contains_key(&owner) {
            let peak = self.authority.peak(&s, OWNER_METADATA)?;
            s.stats.metadata_bytes += OWNER_METADATA;
            s.stats.current_peak_bytes = peak;
            s.owners.insert(owner, true);
        }
        Ok(())
    }
    pub fn retire_owner(&self, owner: OwnerHandle) {
        if let Some(active) = self.authority.lock().owners.get_mut(&owner) {
            *active = false;
        }
    }
    pub fn retire(&self) {
        self.authority.lock().active = false;
    }
    pub fn validate(&self, owner: OwnerHandle, lease: &BytesLease) -> Result<(), BytesError> {
        if !Arc::ptr_eq(&self.authority, &lease.allocation.authority) {
            return Err(BytesError::ForeignAuthority);
        }
        if owner != lease.allocation.owner {
            return Err(BytesError::InvalidOwner);
        }
        self.authority.owner(&self.authority.lock(), owner)
    }
    pub fn pin(&self, owner: OwnerHandle, lease: &BytesLease) -> Result<BytesReadPin, BytesError> {
        if !Arc::ptr_eq(&self.authority, &lease.allocation.authority) {
            return Err(BytesError::ForeignAuthority);
        }
        if owner != lease.allocation.owner {
            return Err(BytesError::InvalidOwner);
        }
        let mut s = self.authority.lock();
        self.authority.owner(&s, owner)?;
        if s.stats.pins >= self.authority.limits.pins {
            return Err(BytesError::Limit("pins"));
        }
        let pinned = s
            .stats
            .pinned_bytes
            .checked_add(lease.allocation.data.capacity())
            .ok_or(BytesError::Limit("pin accounting"))?;
        let peak = self.authority.peak(&s, PIN_METADATA)?;
        s.stats.pins += 1;
        s.stats.pinned_bytes = pinned;
        s.stats.metadata_bytes += PIN_METADATA;
        s.stats.current_peak_bytes = peak;
        Ok(BytesReadPin {
            allocation: lease.allocation.clone(),
        })
    }
    /// Copies an already-authorized, externally bounded input. This ledger owns
    /// the resulting backing and reserves copy work; it cannot measure the
    /// allocation behind the caller's borrowed slice.
    pub fn input(&self, owner: OwnerHandle, data: &[u8]) -> Result<BytesLease, BytesError> {
        // Both resident and staging are checked before allocating/copying input.
        {
            let s = self.authority.lock();
            self.authority.owner(&s, owner)?;
            if s.stats
                .resident_bytes
                .checked_add(data.len())
                .is_none_or(|n| n > self.authority.limits.resident_bytes)
            {
                return Err(BytesError::Limit("resident"));
            }
        }
        let copy = self.reserve_copy(data.len())?;
        let mut stage = self.reserve_staging(owner, data.len())?;
        stage.write(data)?;
        drop(copy);
        stage.seal()?;
        let mut stages = vec![stage];
        Ok(self
            .transfer_batch(owner, &mut stages)?
            .pop()
            .expect("one staged input"))
    }
    pub fn reserve_staging(
        &self,
        owner: OwnerHandle,
        capacity: usize,
    ) -> Result<BytesStaging, BytesError> {
        let mut s = self.authority.lock();
        self.authority.owner(&s, owner)?;
        if capacity > self.authority.limits.block_bytes {
            return Err(BytesError::Limit("block"));
        }
        let total = s
            .stats
            .staging_bytes
            .checked_add(capacity)
            .filter(|n| *n <= self.authority.limits.staging_bytes)
            .ok_or(BytesError::Limit("staging"))?;
        if s.stats.objects >= self.authority.limits.objects {
            return Err(BytesError::Limit("objects"));
        }
        let peak = self.authority.peak(
            &s,
            capacity
                .checked_add(OBJECT_METADATA)
                .ok_or(BytesError::Limit("peak"))?,
        )?;
        // Reservation precedes allocation. No grow/extend operation can allocate.
        s.stats.staging_bytes = total;
        s.stats.objects += 1;
        s.stats.metadata_bytes += OBJECT_METADATA;
        s.stats.current_peak_bytes = peak;
        drop(s);
        let mut stage = BytesStaging {
            authority: self.authority.clone(),
            owner,
            data: Vec::new(),
            reserved: capacity,
            sealed: false,
            charged: true,
        };
        stage
            .data
            .try_reserve_exact(capacity)
            .map_err(|_| BytesError::Allocation)?;
        if stage.data.capacity() != capacity {
            return Err(BytesError::Allocation);
        }
        Ok(stage)
    }
    pub fn validate_staging_batch(
        &self,
        owner: OwnerHandle,
        stages: &[BytesStaging],
    ) -> Result<(), BytesError> {
        let s = self.authority.lock();
        self.authority.owner(&s, owner)?;
        self.check_stages(&s, owner, stages).map(|_| ())
    }
    fn check_stages(
        &self,
        s: &State,
        owner: OwnerHandle,
        stages: &[BytesStaging],
    ) -> Result<usize, BytesError> {
        let mut total = 0usize;
        for stage in stages {
            if !Arc::ptr_eq(&self.authority, &stage.authority) {
                return Err(BytesError::ForeignAuthority);
            }
            if owner != stage.owner {
                return Err(BytesError::InvalidOwner);
            }
            if !stage.sealed {
                return Err(BytesError::Unsealed);
            }
            total = total
                .checked_add(stage.reserved)
                .ok_or(BytesError::Limit("resident"))?;
        }
        s.stats
            .resident_bytes
            .checked_add(total)
            .filter(|n| *n <= self.authority.limits.resident_bytes)
            .ok_or(BytesError::Limit("resident"))
    }
    /// Failure preserves every staging object. Success consumes the whole batch.
    /// Caller preflights its ticket/FIFO and reference slots before invoking this.
    pub fn transfer_batch(
        &self,
        owner: OwnerHandle,
        stages: &mut Vec<BytesStaging>,
    ) -> Result<Vec<BytesLease>, BytesError> {
        let mut leases = Vec::new();
        leases
            .try_reserve_exact(stages.len())
            .map_err(|_| BytesError::Allocation)?;
        let mut s = self.authority.lock();
        self.authority.owner(&s, owner)?;
        let resident = self.check_stages(&s, owner, stages)?;
        let total = resident - s.stats.resident_bytes;
        let lease_count = s
            .stats
            .leases
            .checked_add(stages.len())
            .ok_or(BytesError::Limit("lease accounting"))?;
        // No further Result-producing operation follows this commit point.
        s.stats.resident_bytes = resident;
        s.stats.staging_bytes -= total;
        s.stats.leases = lease_count;
        for mut stage in stages.drain(..) {
            stage.charged = false;
            leases.push(BytesLease {
                allocation: Arc::new(Allocation {
                    authority: self.authority.clone(),
                    owner,
                    data: std::mem::take(&mut stage.data),
                }),
            });
        }
        Ok(leases)
    }
    /// Reserves a separate physical guest/transport copy, not a shared read pin.
    /// Keep the returned guard until the actual transport/guest copy is freed.
    pub fn reserve_copy(&self, bytes: usize) -> Result<BytesCopyReservation, BytesError> {
        let mut s = self.authority.lock();
        if !s.active {
            return Err(BytesError::Retired);
        }
        let peak = self.authority.peak(
            &s,
            bytes
                .checked_add(COPY_METADATA)
                .ok_or(BytesError::Limit("copy"))?,
        )?;
        s.stats.copy_bytes = s
            .stats
            .copy_bytes
            .checked_add(bytes)
            .ok_or(BytesError::Limit("copy"))?;
        s.stats.metadata_bytes += COPY_METADATA;
        s.stats.copies += 1;
        s.stats.current_peak_bytes = peak;
        Ok(BytesCopyReservation {
            authority: self.authority.clone(),
            bytes,
        })
    }
}
impl Drop for BytesIssuer {
    fn drop(&mut self) {
        self.retire();
    }
}
struct Allocation {
    authority: Arc<Authority>,
    owner: OwnerHandle,
    data: Vec<u8>,
}
impl Drop for Allocation {
    fn drop(&mut self) {
        let mut s = self.authority.lock();
        let capacity = self.data.capacity();
        drop(std::mem::take(&mut self.data));
        s.stats.resident_bytes -= capacity;
        s.stats.objects -= 1;
        s.stats.metadata_bytes -= OBJECT_METADATA;
        s.stats.current_peak_bytes -= capacity + OBJECT_METADATA;
    }
}
/// Immutable capability. It cannot be constructed from raw bytes, IDs or serde.
///
/// ```compile_fail
/// use blueprint::BytesLease;
/// let lease: BytesLease = vec![1_u8, 2].into();
/// ```
/// ```compile_fail
/// use blueprint::BytesLease;
/// let lease = BytesLease { allocation: None };
/// ```
/// ```compile_fail
/// use blueprint::BytesLease;
/// fn reveal(lease: &BytesLease) -> &[u8] { lease.as_slice() }
/// ```
pub struct BytesLease {
    allocation: Arc<Allocation>,
}
impl BytesLease {
    pub fn len(&self) -> usize {
        self.allocation.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl Clone for BytesLease {
    fn clone(&self) -> Self {
        let mut s = self.allocation.authority.lock();
        s.stats.leases = s
            .stats
            .leases
            .checked_add(1)
            .expect("Bytes lease slot count overflow");
        Self {
            allocation: self.allocation.clone(),
        }
    }
}
impl Drop for BytesLease {
    fn drop(&mut self) {
        self.allocation.authority.lock().stats.leases -= 1;
    }
}
impl PartialEq for BytesLease {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.allocation, &other.allocation)
    }
}
impl Eq for BytesLease {}
impl fmt::Debug for BytesLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesLease")
            .field("owner", &self.allocation.owner)
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}
/// Already-authorized physical read guard. Retirement forbids new pins but does
/// not invalidate memory held by a running guest; Drop releases that retention.
pub struct BytesReadPin {
    allocation: Arc<Allocation>,
}
impl BytesReadPin {
    pub fn as_slice(&self) -> &[u8] {
        &self.allocation.data
    }
    pub fn len(&self) -> usize {
        self.allocation.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl fmt::Debug for BytesReadPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesReadPin")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}
impl Drop for BytesReadPin {
    fn drop(&mut self) {
        let mut s = self.allocation.authority.lock();
        s.stats.pins -= 1;
        s.stats.pinned_bytes -= self.allocation.data.capacity();
        s.stats.metadata_bytes -= PIN_METADATA;
        s.stats.current_peak_bytes -= PIN_METADATA;
    }
}
pub struct BytesStaging {
    authority: Arc<Authority>,
    owner: OwnerHandle,
    data: Vec<u8>,
    reserved: usize,
    sealed: bool,
    charged: bool,
}
impl BytesStaging {
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn capacity(&self) -> usize {
        self.reserved
    }
    pub fn is_sealed(&self) -> bool {
        self.sealed
    }
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), BytesError> {
        let s = self.authority.lock();
        self.authority.owner(&s, self.owner)?;
        if self.sealed {
            return Err(BytesError::Limit("sealed staging"));
        }
        if self
            .data
            .len()
            .checked_add(bytes.len())
            .is_none_or(|n| n > self.reserved)
        {
            return Err(BytesError::Limit("staging write"));
        }
        self.data.extend_from_slice(bytes);
        Ok(())
    }
    pub fn seal(&mut self) -> Result<(), BytesError> {
        self.authority.owner(&self.authority.lock(), self.owner)?;
        self.sealed = true;
        Ok(())
    }
}
impl fmt::Debug for BytesStaging {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesStaging")
            .field("len", &self.len())
            .field("capacity", &self.reserved)
            .field("sealed", &self.sealed)
            .finish_non_exhaustive()
    }
}
impl Drop for BytesStaging {
    fn drop(&mut self) {
        if self.charged {
            let mut s = self.authority.lock();
            drop(std::mem::take(&mut self.data));
            s.stats.staging_bytes -= self.reserved;
            s.stats.objects -= 1;
            s.stats.metadata_bytes -= OBJECT_METADATA;
            s.stats.current_peak_bytes -= self.reserved + OBJECT_METADATA;
        }
    }
}
pub struct BytesCopyReservation {
    authority: Arc<Authority>,
    bytes: usize,
}
impl BytesCopyReservation {
    pub fn len(&self) -> usize {
        self.bytes
    }
    pub fn is_empty(&self) -> bool {
        self.bytes == 0
    }
}
impl fmt::Debug for BytesCopyReservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesCopyReservation")
            .field("len", &self.bytes)
            .finish()
    }
}
impl Drop for BytesCopyReservation {
    fn drop(&mut self) {
        let mut s = self.authority.lock();
        s.stats.copy_bytes -= self.bytes;
        s.stats.copies -= 1;
        s.stats.metadata_bytes -= COPY_METADATA;
        s.stats.current_peak_bytes -= self.bytes + COPY_METADATA;
    }
}

#[cfg(test)]
#[path = "bytes_tests.rs"]
mod tests;
