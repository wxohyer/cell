//! Read-only diagnostic data and private same-snapshot publication state.
//! Public summaries are observations, never permission to publish GPU contents.
use std::sync::{Arc, atomic::AtomicU64};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TraceDiagnosticSummary {
    mask: u32,
}
impl TraceDiagnosticSummary {
    pub const INPUT: u32 = 1;
    pub const QUERY: u32 = 2;
    pub const COINCIDENT: u32 = 4;
    pub const LIMIT: u32 = 8;
    pub const NUMERIC: u32 = 16;
    pub const EVENT: u32 = 32;
    pub const BSDF: u32 = 64;
    pub const SETTINGS: u32 = 128;
    pub const STATIC_GEOMETRY: u32 = 256;
    pub const KNOWN_BITS: u32 = 511;

    pub fn bits(self) -> u32 {
        self.mask
    }
    pub fn known_bits(self) -> u32 {
        self.mask & Self::KNOWN_BITS
    }
    pub fn unknown_bits(self) -> u32 {
        self.mask & !Self::KNOWN_BITS
    }
    /// The existing image count is the only invalid-count authority. A legacy
    /// nonzero count with mask zero still fails; any mask also fails on its own.
    pub fn validate(self, invalid_samples: u64) -> Result<(), String> {
        if self.unknown_bits() != 0 {
            return Err(format!(
                "Unknown path tracing diagnostic bits: 0x{:x} (invalid samples: {invalid_samples})",
                self.unknown_bits()
            ));
        }
        if self.mask != 0 {
            let first = [
                (Self::INPUT, "input"),
                (Self::QUERY, "query"),
                (Self::COINCIDENT, "coincident surface"),
                (Self::LIMIT, "query limit"),
                (Self::NUMERIC, "numeric"),
                (Self::EVENT, "event"),
                (Self::BSDF, "BSDF"),
                (Self::SETTINGS, "settings"),
                (Self::STATIC_GEOMETRY, "static geometry"),
            ]
            .into_iter()
            .find(|(bit, _)| self.mask & *bit != 0)
            .unwrap()
            .1;
            return Err(format!(
                "Path tracing diagnostic failure: {first}; mask=0x{:x}, invalid samples={invalid_samples}",
                self.mask
            ));
        }
        if invalid_samples != 0 {
            return Err(format!(
                "Path tracing has invalid samples: {invalid_samples}"
            ));
        }
        Ok(())
    }
    pub(super) fn include_observed(&mut self, mask: u32) {
        self.mask |= mask;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SnapshotStamp {
    pub epoch: u32,
    pub mutation: u64,
    pub width: u32,
    pub height: u32,
    pub spp: u32,
}
impl SnapshotStamp {
    pub(super) fn matches(self, epoch: u32, mutation: u64, size: (u32, u32)) -> bool {
        self.epoch == epoch && self.mutation == mutation && (self.width, self.height) == size
    }
}
pub(super) struct ReadbackOrigin {
    pub owner: Arc<AtomicU64>,
    pub epoch: u32,
    pub mutation: u64,
    pub width: u32,
    pub height: u32,
}
/// Only a real ticket decoder constructs this. Public TraceImage fields and
/// diagnostic summaries cannot be converted into a proof.
pub(in crate::pathtrace) struct VerifiedSweepProof {
    pub(super) owner: Arc<AtomicU64>,
    pub(super) stamp: SnapshotStamp,
}
impl ReadbackOrigin {
    pub(super) fn verified(&self, spp: u32) -> VerifiedSweepProof {
        VerifiedSweepProof {
            owner: self.owner.clone(),
            stamp: SnapshotStamp {
                epoch: self.epoch,
                mutation: self.mutation,
                width: self.width,
                height: self.height,
                spp,
            },
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SweepPhase {
    Sampling,
    Readback(u32),
    Verified(SnapshotStamp),
    Publishing(SnapshotStamp),
    Complete(SnapshotStamp),
    Failed,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct PublicationValidation {
    mutation: u64,
    phase: SweepPhase,
}
impl Default for PublicationValidation {
    fn default() -> Self {
        Self {
            mutation: 0,
            phase: SweepPhase::Sampling,
        }
    }
}
impl PublicationValidation {
    pub(super) fn mutation(&self) -> u64 {
        self.mutation
    }
    pub(super) fn failed(&self) -> bool {
        self.phase == SweepPhase::Failed
    }
    pub(super) fn fail(&mut self) {
        self.phase = SweepPhase::Failed;
    }
    pub(super) fn invalidate(&mut self) {
        match self.mutation.checked_add(1) {
            Some(next) => {
                self.mutation = next;
                self.phase = SweepPhase::Sampling;
            }
            None => self.fail(),
        }
    }
    pub(super) fn can_sample(&self) -> bool {
        matches!(self.phase, SweepPhase::Sampling | SweepPhase::Complete(_))
    }
    pub(super) fn request_readback(&mut self, spp: u32) -> Result<(), String> {
        if spp == 0 || self.failed() {
            return Err("No valid completed thin sweep is available".into());
        }
        match self.phase {
            SweepPhase::Sampling | SweepPhase::Complete(_) => {
                self.phase = SweepPhase::Readback(spp)
            }
            SweepPhase::Readback(expected) if expected == spp => {}
            _ => return Err("Thin sweep validation/publication is already pending".into()),
        }
        Ok(())
    }
    pub(super) fn expected_spp(&self) -> Option<u32> {
        if let SweepPhase::Readback(spp) = self.phase {
            Some(spp)
        } else {
            None
        }
    }
    pub(super) fn accept(&mut self, stamp: SnapshotStamp) -> Result<(), String> {
        if stamp.mutation != self.mutation || self.expected_spp() != Some(stamp.spp) {
            return Err("Validated thin sweep is stale or is not the requested sweep".into());
        }
        self.phase = SweepPhase::Verified(stamp);
        Ok(())
    }
    pub(super) fn ready(&self) -> Option<SnapshotStamp> {
        if let SweepPhase::Verified(stamp) = self.phase {
            Some(stamp)
        } else {
            None
        }
    }
    pub(super) fn begin_copy(&mut self, stamp: SnapshotStamp) {
        debug_assert_eq!(self.ready(), Some(stamp));
        self.phase = SweepPhase::Publishing(stamp);
    }
    pub(super) fn copy_matches(&self, stamp: SnapshotStamp) -> bool {
        self.phase == SweepPhase::Publishing(stamp) && self.mutation == stamp.mutation
    }
    pub(super) fn copy_finished(&mut self, stamp: SnapshotStamp) {
        if self.copy_matches(stamp) {
            self.phase = SweepPhase::Complete(stamp);
        }
    }
    pub(super) fn copy_abandoned(&mut self, stamp: SnapshotStamp) {
        if self.copy_matches(stamp) {
            self.phase = SweepPhase::Verified(stamp);
        }
    }
    pub(super) fn finish_without_copy(&mut self) {
        if let SweepPhase::Verified(stamp) = self.phase {
            self.phase = SweepPhase::Complete(stamp);
        }
    }
    pub(super) fn completed(&self) -> Option<SnapshotStamp> {
        if let SweepPhase::Complete(stamp) = self.phase {
            Some(stamp)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stamp(mutation: u64, spp: u32) -> SnapshotStamp {
        SnapshotStamp {
            epoch: 1,
            mutation,
            width: 16,
            height: 16,
            spp,
        }
    }
    #[test]
    fn known_unknown_and_legacy_count_are_independent_failures() {
        assert_eq!(TraceDiagnosticSummary::KNOWN_BITS, 511);
        assert!(TraceDiagnosticSummary::default().validate(0).is_ok());
        assert!(TraceDiagnosticSummary::default().validate(1).is_err());
        for bit in 0..9 {
            let summary = TraceDiagnosticSummary { mask: 1 << bit };
            assert_eq!(summary.known_bits(), 1 << bit);
            assert_eq!(summary.unknown_bits(), 0);
            assert!(summary.validate(0).is_err());
            assert!(summary.validate(1).is_err());
        }
        let unknown = TraceDiagnosticSummary { mask: 512 | 64 };
        assert_eq!(unknown.known_bits(), 64);
        assert_eq!(unknown.unknown_bits(), 512);
        assert!(unknown.validate(0).unwrap_err().contains("Unknown"));
    }
    #[test]
    fn sweep_stays_frozen_through_readback_and_copy_then_allows_next_sample() {
        let mut gate = PublicationValidation::default();
        assert!(gate.can_sample());
        gate.invalidate();
        gate.request_readback(1).unwrap();
        assert!(!gate.can_sample());
        let first = stamp(gate.mutation(), 1);
        gate.accept(first).unwrap();
        assert!(!gate.can_sample());
        gate.begin_copy(first);
        assert!(!gate.can_sample());
        gate.copy_finished(first);
        assert_eq!(gate.completed(), Some(first));
        assert!(gate.can_sample());
        gate.invalidate();
        assert!(gate.ready().is_none());
        gate.request_readback(2).unwrap();
        assert!(gate.accept(first).is_err());
        let second = stamp(gate.mutation(), 2);
        gate.accept(second).unwrap();
        gate.finish_without_copy();
        assert_eq!(gate.completed(), Some(second));
    }
    #[test]
    fn immutable_stamp_rejects_each_changed_snapshot_axis() {
        let current = stamp(9, 2);
        assert!(current.matches(1, 9, (16, 16)));
        assert!(!current.matches(2, 9, (16, 16)));
        assert!(!current.matches(1, 10, (16, 16)));
        assert!(!current.matches(1, 9, (17, 16)));
        assert!(!current.matches(1, 9, (16, 17)));
        let mut gate = PublicationValidation::default();
        gate.request_readback(2).unwrap();
        assert!(gate.accept(stamp(0, 1)).is_err());
    }
    #[test]
    fn cancelled_stale_and_exhausted_state_never_promotes_a_front() {
        let mut gate = PublicationValidation::default();
        gate.request_readback(1).unwrap();
        let first = stamp(0, 1);
        gate.accept(first).unwrap();
        gate.begin_copy(first);
        gate.copy_abandoned(first);
        assert_eq!(gate.ready(), Some(first));
        gate.begin_copy(first);
        gate.invalidate();
        gate.copy_finished(first);
        assert!(gate.completed().is_none());
        gate.fail();
        assert!(!gate.can_sample());
        assert!(gate.request_readback(1).is_err());
        gate.mutation = u64::MAX;
        gate.invalidate();
        assert!(gate.failed());
    }
}
