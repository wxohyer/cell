//! Checked admission for caller-declared managed CPU layout.
//!
//! This domain owns only its numerical reservations. ResourceCache, Project and
//! callers retain their original payload, permission and lifecycle authority.
//! A receipt must outlive the allocation/envelope it covers. Unknown loader,
//! external-owner, allocator and runtime storage is not granted by this API.
use std::{
    alloc::Layout,
    fmt,
    sync::{Arc, Mutex, atomic::AtomicUsize},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedSourceAdmissionError {
    Overflow,
    LimitExceeded {
        limit_bytes: u64,
        live_reserved_bytes: u64,
        additional_bytes: u64,
    },
    WrongDomain,
    DuplicateOwner,
    ConsumedReceipt,
    OwnerIdentityExhausted,
    Poisoned,
    AccountingCorrupted,
}
impl fmt::Display for ManagedSourceAdmissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow => f.write_str("managed source admission arithmetic overflow"),
            Self::LimitExceeded {
                limit_bytes,
                live_reserved_bytes,
                additional_bytes,
            } => write!(
                f,
                "managed source admission exceeds {limit_bytes} bytes: {live_reserved_bytes} live + {additional_bytes} requested"
            ),
            Self::WrongDomain => f.write_str("managed source receipt belongs to another domain"),
            Self::DuplicateOwner => f.write_str("duplicate managed source receipt owner"),
            Self::ConsumedReceipt => f.write_str("managed source receipt was already consumed"),
            Self::OwnerIdentityExhausted => f.write_str("managed source owner identity exhausted"),
            Self::Poisoned => f.write_str("managed source admission mutex is poisoned"),
            Self::AccountingCorrupted => {
                f.write_str("managed source admission accounting is corrupted")
            }
        }
    }
}
impl std::error::Error for ManagedSourceAdmissionError {}

type Result<T> = std::result::Result<T, ManagedSourceAdmissionError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagedSourceSnapshot {
    pub limit_bytes: u64,
    /// Actual Arc header, State and Mutex value layout, counted exactly once.
    /// Allocator bookkeeping and platform Mutex internals remain excluded.
    pub control_reserve_bytes: u64,
    /// Includes control_reserve_bytes even when no caller receipt is active.
    pub live_reserved_bytes: u64,
    pub peak_reserved_bytes: u64,
    pub active_receipts: u64,
}

struct State {
    live: u64,
    peak: u64,
    active: u64,
    next_owner: u64,
    corrupted: bool,
}
struct Domain {
    limit: u64,
    control: u64,
    state: Mutex<State>,
}
/// Cloning this handle aliases the same admission authority and control allocation.
/// No raw Arc/Weak or mutable state is exposed.
#[derive(Clone)]
pub struct ManagedSourceAdmission {
    domain: Arc<Domain>,
}
/// One unique reservation. It cannot be cloned or reconstructed by the caller.
///
/// Drop releases the declared amount; the caller must ensure the real covered
/// owners are already destroyed. This is not an allocation or completion signal.
#[must_use = "retain the receipt until all allocations it covers have retired"]
pub struct ManagedSourceReceipt {
    domain: Arc<Domain>,
    owner: u64,
    bytes: u64,
}
// Both public slice forms enter one algorithm. Borrowed receipts support a
// fixed-size caller array without a temporary Vec allocation.
trait OwnedReceipts {
    fn len(&self) -> usize;
    fn receipt(&self, index: usize) -> &ManagedSourceReceipt;
    fn consume(&mut self);
}
impl OwnedReceipts for [ManagedSourceReceipt] {
    fn len(&self) -> usize {
        <[ManagedSourceReceipt]>::len(self)
    }
    fn receipt(&self, index: usize) -> &ManagedSourceReceipt {
        &self[index]
    }
    fn consume(&mut self) {
        for receipt in self {
            receipt.owner = 0;
            receipt.bytes = 0;
        }
    }
}
impl OwnedReceipts for [&mut ManagedSourceReceipt] {
    fn len(&self) -> usize {
        <[&mut ManagedSourceReceipt]>::len(self)
    }
    fn receipt(&self, index: usize) -> &ManagedSourceReceipt {
        &*self[index]
    }
    fn consume(&mut self) {
        for receipt in self {
            receipt.owner = 0;
            receipt.bytes = 0;
        }
    }
}
impl fmt::Debug for ManagedSourceAdmission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManagedSourceAdmission")
            .field("snapshot", &self.snapshot())
            .finish()
    }
}
impl fmt::Debug for ManagedSourceReceipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManagedSourceReceipt")
            .field("reserved_bytes", &self.bytes)
            .field("active", &self.is_active())
            .finish()
    }
}
impl ManagedSourceAdmission {
    /// Pure layout witness. It constructs no Arc, Mutex or budget owner.
    pub fn control_layout_bytes() -> Result<u64> {
        let (layout, _) = Layout::new::<[AtomicUsize; 2]>()
            .extend(Layout::new::<Domain>())
            .map_err(|_| ManagedSourceAdmissionError::Overflow)?;
        u64::try_from(layout.pad_to_align().size())
            .map_err(|_| ManagedSourceAdmissionError::Overflow)
    }
    /// The caller chooses its existing limit; no larger or default limit is implied.
    /// The concrete domain allocation is admitted before Arc::new.
    pub fn new(limit_bytes: u64) -> Result<Self> {
        let control = Self::control_layout_bytes()?;
        if control > limit_bytes {
            return Err(ManagedSourceAdmissionError::LimitExceeded {
                limit_bytes,
                live_reserved_bytes: 0,
                additional_bytes: control,
            });
        }
        Ok(Self {
            domain: Arc::new(Domain {
                limit: limit_bytes,
                control,
                state: Mutex::new(State {
                    live: control,
                    peak: control,
                    active: 0,
                    next_owner: 1,
                    corrupted: false,
                }),
            }),
        })
    }
    pub fn same_domain(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.domain, &other.domain)
    }
    /// Identity only; this does not certify payload ownership or completion.
    pub fn owns(&self, receipt: &ManagedSourceReceipt) -> bool {
        Arc::ptr_eq(&self.domain, &receipt.domain)
    }
    pub fn snapshot(&self) -> Result<ManagedSourceSnapshot> {
        let state = self
            .domain
            .state
            .lock()
            .map_err(|_| ManagedSourceAdmissionError::Poisoned)?;
        if state.corrupted {
            return Err(ManagedSourceAdmissionError::AccountingCorrupted);
        }
        Ok(ManagedSourceSnapshot {
            limit_bytes: self.domain.limit,
            control_reserve_bytes: self.domain.control,
            live_reserved_bytes: state.live,
            peak_reserved_bytes: state.peak,
            active_receipts: state.active,
        })
    }
    pub fn reserve(&self, bytes: u64) -> Result<ManagedSourceReceipt> {
        self.cover_owned(&mut [], bytes)
    }
    /// Atomically replace these owned receipts with one conservative envelope.
    ///
    /// The new amount is max(peak, sum(old amounts)); unrelated receipts and the
    /// fixed control reserve remain charged. No existing live total is reduced.
    /// All identity/capacity/arithmetic checks precede mutation. On failure every
    /// old receipt and the domain snapshot remain unchanged. On success the old
    /// receipts become consumed, so their later Drop cannot refund twice.
    ///
    /// This function runs no callback, allocator or covered-owner destructor
    /// under the domain mutex. It does not discover aliases or remove Missing.
    pub fn cover_owned(
        &self,
        owned: &mut [ManagedSourceReceipt],
        peak: u64,
    ) -> Result<ManagedSourceReceipt> {
        self.cover_impl(owned, peak)
    }
    /// Atomic cover from distinct real owners via a fixed reference array.
    /// Semantics and failure guarantees are identical to cover_owned.
    pub fn cover_refs(
        &self,
        owned: &mut [&mut ManagedSourceReceipt],
        peak: u64,
    ) -> Result<ManagedSourceReceipt> {
        self.cover_impl(owned, peak)
    }
    fn cover_impl<T: OwnedReceipts + ?Sized>(
        &self,
        owned: &mut T,
        peak: u64,
    ) -> Result<ManagedSourceReceipt> {
        let mut old = 0u64;
        for index in 0..owned.len() {
            let receipt = owned.receipt(index);
            if !self.owns(receipt) {
                return Err(ManagedSourceAdmissionError::WrongDomain);
            }
            if !receipt.is_active() {
                return Err(ManagedSourceAdmissionError::ConsumedReceipt);
            }
            if (0..index).any(|prior| owned.receipt(prior).owner == receipt.owner) {
                return Err(ManagedSourceAdmissionError::DuplicateOwner);
            }
            old = old
                .checked_add(receipt.bytes)
                .ok_or(ManagedSourceAdmissionError::Overflow)?;
        }
        let bytes = peak.max(old);
        let additional = bytes - old;
        let consumed =
            u64::try_from(owned.len()).map_err(|_| ManagedSourceAdmissionError::Overflow)?;
        let mut state = self
            .domain
            .state
            .lock()
            .map_err(|_| ManagedSourceAdmissionError::Poisoned)?;
        if state.corrupted {
            return Err(ManagedSourceAdmissionError::AccountingCorrupted);
        }
        let live = state
            .live
            .checked_add(additional)
            .ok_or(ManagedSourceAdmissionError::Overflow)?;
        if live > self.domain.limit {
            return Err(ManagedSourceAdmissionError::LimitExceeded {
                limit_bytes: self.domain.limit,
                live_reserved_bytes: state.live,
                additional_bytes: additional,
            });
        }
        let active = state
            .active
            .checked_sub(consumed)
            .and_then(|remaining| remaining.checked_add(1))
            .ok_or(ManagedSourceAdmissionError::AccountingCorrupted)?;
        let next_owner = state
            .next_owner
            .checked_add(1)
            .ok_or(ManagedSourceAdmissionError::OwnerIdentityExhausted)?;
        let owner = state.next_owner;
        // No fallible operation or destructor after this point.
        owned.consume();
        state.next_owner = next_owner;
        state.active = active;
        state.live = live;
        state.peak = state.peak.max(live);
        Ok(ManagedSourceReceipt {
            domain: self.domain.clone(),
            owner,
            bytes,
        })
    }
}
impl ManagedSourceReceipt {
    pub fn reserved_bytes(&self) -> u64 {
        self.bytes
    }
    pub fn is_active(&self) -> bool {
        self.owner != 0
    }
}
impl Drop for ManagedSourceReceipt {
    fn drop(&mut self) {
        if !self.is_active() {
            return;
        }
        // Poison does not prevent original reservation cleanup. New admissions
        // still reject the poisoned mutex; impossible arithmetic stays sticky.
        let mut state = self
            .domain
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match (
            state.live.checked_sub(self.bytes),
            state.active.checked_sub(1),
        ) {
            (Some(live), Some(active)) if live >= self.domain.control => {
                state.live = live;
                state.active = active;
            }
            _ => state.corrupted = true,
        }
        self.owner = 0;
        self.bytes = 0;
        // State contains only scalars. The lock leaves scope before this receipt's
        // Arc field is dropped; no covered payload or callback is dropped here.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn budget(payload: u64) -> ManagedSourceAdmission {
        ManagedSourceAdmission::new(
            ManagedSourceAdmission::control_layout_bytes().unwrap() + payload,
        )
        .unwrap()
    }
    #[test]
    fn control_layout_is_admitted_first_and_handle_clones_share_one_reserve() {
        let control = ManagedSourceAdmission::control_layout_bytes().unwrap();
        assert!(
            control
                >= std::mem::size_of::<Domain>() as u64
                    + 2 * std::mem::size_of::<AtomicUsize>() as u64
        );
        assert!(ManagedSourceAdmission::new(control - 1).is_err());
        let domain = ManagedSourceAdmission::new(control).unwrap();
        let alias = domain.clone();
        assert!(domain.same_domain(&alias));
        assert_eq!(alias.snapshot().unwrap(), domain.snapshot().unwrap());
        assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, control);
        let zero = domain.reserve(0).unwrap();
        assert!(zero.is_active());
        assert_eq!(domain.snapshot().unwrap().active_receipts, 1);
        assert!(domain.reserve(1).is_err());
        drop(zero);
        assert_eq!(domain.snapshot().unwrap().active_receipts, 0);
    }
    #[test]
    fn exact_limit_plus_one_and_overflow_are_atomic() {
        let domain = budget(17);
        let receipt = domain.reserve(17).unwrap();
        let full = domain.snapshot().unwrap();
        assert!(matches!(
            domain.reserve(1),
            Err(ManagedSourceAdmissionError::LimitExceeded { .. })
        ));
        assert_eq!(domain.snapshot().unwrap(), full);
        assert_eq!(
            domain.reserve(u64::MAX).unwrap_err(),
            ManagedSourceAdmissionError::Overflow
        );
        assert_eq!(domain.snapshot().unwrap(), full);
        drop(receipt);
        let after = domain.snapshot().unwrap();
        assert_eq!(after.live_reserved_bytes, after.control_reserve_bytes);
        assert_eq!(after.peak_reserved_bytes, full.live_reserved_bytes);
    }
    #[test]
    fn receipts_keep_the_domain_and_charge_alive_after_handle_drop() {
        let domain = budget(31);
        let observer = domain.clone();
        let receipt = domain.reserve(31).unwrap();
        drop(domain);
        assert_eq!(
            observer.snapshot().unwrap().live_reserved_bytes,
            observer.domain.control + 31
        );
        drop(receipt);
        assert_eq!(
            observer.snapshot().unwrap().live_reserved_bytes,
            observer.domain.control
        );
    }
    #[test]
    fn cover_transfers_only_owned_receipts_without_refund_or_reduction() {
        let domain = budget(100);
        let unrelated = domain.reserve(11).unwrap();
        let mut old = [domain.reserve(20).unwrap(), domain.reserve(30).unwrap()];
        let before = domain.snapshot().unwrap();
        let merged = domain.cover_owned(&mut old, 40).unwrap();
        assert_eq!(merged.reserved_bytes(), 50);
        assert!(
            old.iter()
                .all(|r| !r.is_active() && r.reserved_bytes() == 0)
        );
        let covered = domain.snapshot().unwrap();
        assert_eq!(covered.live_reserved_bytes, before.live_reserved_bytes);
        assert_eq!(covered.active_receipts, 2);
        drop(old);
        assert_eq!(domain.snapshot().unwrap(), covered);
        let mut next = [merged];
        let enlarged = domain.cover_owned(&mut next, 70).unwrap();
        assert_eq!(enlarged.reserved_bytes(), 70);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            domain.domain.control + 81
        );
        drop(next);
        drop(enlarged);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            domain.domain.control + unrelated.reserved_bytes()
        );
    }
    #[test]
    fn failed_cover_preserves_receipts_amounts_owner_ids_and_domain() {
        let domain = budget(60);
        let _other = domain.reserve(20).unwrap();
        let mut old = [domain.reserve(10).unwrap(), domain.reserve(30).unwrap()];
        let before = domain.snapshot().unwrap();
        let ids = old.each_ref().map(|r| r.owner);
        assert!(matches!(
            domain.cover_owned(&mut old, 41),
            Err(ManagedSourceAdmissionError::LimitExceeded { .. })
        ));
        assert_eq!(old.each_ref().map(|r| r.owner), ids);
        assert_eq!(old.each_ref().map(|r| r.bytes), [10, 30]);
        assert_eq!(domain.snapshot().unwrap(), before);
        assert_eq!(
            domain.cover_owned(&mut old, u64::MAX).unwrap_err(),
            ManagedSourceAdmissionError::Overflow
        );
        assert_eq!(domain.snapshot().unwrap(), before);
    }
    #[test]
    fn wrong_domain_duplicate_and_consumed_owners_never_mutate() {
        let domain = budget(80);
        let other = budget(80);
        let mut foreign = [other.reserve(9).unwrap()];
        let before = domain.snapshot().unwrap();
        let foreign_before = other.snapshot().unwrap();
        assert_eq!(
            domain.cover_owned(&mut foreign, 12).unwrap_err(),
            ManagedSourceAdmissionError::WrongDomain
        );
        assert_eq!(domain.snapshot().unwrap(), before);
        assert_eq!(other.snapshot().unwrap(), foreign_before);
        let mut owned = [domain.reserve(7).unwrap(), domain.reserve(8).unwrap()];
        let true_owner = owned[1].owner;
        // Model a duplicated private witness without exposing a cloning API.
        owned[1].owner = owned[0].owner;
        let before = domain.snapshot().unwrap();
        assert_eq!(
            domain.cover_owned(&mut owned, 15).unwrap_err(),
            ManagedSourceAdmissionError::DuplicateOwner
        );
        assert_eq!(domain.snapshot().unwrap(), before);
        assert_eq!(owned.each_ref().map(|r| r.bytes), [7, 8]);
        owned[1].owner = true_owner;
        let merged = domain.cover_owned(&mut owned, 15).unwrap();
        let before = domain.snapshot().unwrap();
        assert_eq!(
            domain.cover_owned(&mut owned, 15).unwrap_err(),
            ManagedSourceAdmissionError::ConsumedReceipt
        );
        assert_eq!(domain.snapshot().unwrap(), before);
        drop(merged);
    }
    #[test]
    fn identity_exhaustion_fails_without_consuming_or_reusing_an_owner() {
        let domain = budget(50);
        let mut receipt = [domain.reserve(3).unwrap()];
        domain.domain.state.lock().unwrap().next_owner = u64::MAX;
        let before = domain.snapshot().unwrap();
        assert_eq!(
            domain.reserve(1).unwrap_err(),
            ManagedSourceAdmissionError::OwnerIdentityExhausted
        );
        assert_eq!(
            domain.cover_owned(&mut receipt, 5).unwrap_err(),
            ManagedSourceAdmissionError::OwnerIdentityExhausted
        );
        assert!(receipt[0].is_active());
        assert_eq!(receipt[0].reserved_bytes(), 3);
        assert_eq!(domain.snapshot().unwrap(), before);
    }
    #[test]
    fn borrowed_owner_cover_uses_the_same_atomic_checks_and_drop_semantics() {
        let domain = budget(24);
        let mut entry = domain.reserve(5).unwrap();
        let mut cache = domain.reserve(7).unwrap();
        let before = domain.snapshot().unwrap();
        assert!(matches!(
            domain.cover_refs(&mut [&mut entry, &mut cache], 25),
            Err(ManagedSourceAdmissionError::LimitExceeded { .. })
        ));
        assert_eq!(domain.snapshot().unwrap(), before);
        assert_eq!((entry.reserved_bytes(), cache.reserved_bytes()), (5, 7));
        let merged = domain
            .cover_refs(&mut [&mut entry, &mut cache], 15)
            .unwrap();
        assert_eq!(merged.reserved_bytes(), 15);
        assert!(!entry.is_active() && !cache.is_active());
        assert_eq!(domain.snapshot().unwrap().active_receipts, 1);
        drop(entry);
        drop(cache);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            domain.domain.control + 15
        );
        drop(merged);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            domain.domain.control
        );
    }
    #[test]
    fn portable_handles_and_receipts_have_no_unsafe_send_requirement() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<ManagedSourceAdmission>();
        send_sync::<ManagedSourceReceipt>();
        send_sync::<ManagedSourceSnapshot>();
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn real_concurrent_reservations_obey_one_cap_until_actual_receipt_drop() {
        use std::sync::Barrier;
        let domain = budget(8);
        let start = Arc::new(Barrier::new(17));
        let held = Arc::new(Barrier::new(17));
        let release = Arc::new(Barrier::new(17));
        let workers: Vec<_> = (0..16)
            .map(|_| {
                let (domain, start, held, release) =
                    (domain.clone(), start.clone(), held.clone(), release.clone());
                std::thread::spawn(move || {
                    start.wait();
                    let receipt = domain.reserve(1).ok();
                    held.wait();
                    release.wait();
                    receipt.is_some()
                })
            })
            .collect();
        start.wait();
        held.wait();
        let full = domain.snapshot().unwrap();
        assert_eq!(full.live_reserved_bytes, full.control_reserve_bytes + 8);
        assert_eq!(full.active_receipts, 8);
        assert!(domain.reserve(1).is_err());
        release.wait();
        let successes = workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .filter(|success| *success)
            .count();
        assert_eq!(successes, 8);
        let after = domain.snapshot().unwrap();
        assert_eq!(after.live_reserved_bytes, after.control_reserve_bytes);
        assert_eq!(after.active_receipts, 0);
        assert_eq!(after.peak_reserved_bytes, full.live_reserved_bytes);
    }
}
