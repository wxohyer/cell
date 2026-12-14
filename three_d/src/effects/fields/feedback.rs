//! Host-owned pending impulses. They never modify a field being sampled.
use super::{AssetError, AssetResult, FieldSnapshot, FieldStamp, LocalId, Vector, finite, require};
use crate::effects::MAX_PARTICLES;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldImpulse {
    /// World-space point in metres and impulse in N·s.
    pub point: Vector,
    pub impulse: Vector,
}

/// A single-use batch for one target system. Dropping a discarded frame drops the batch.
pub struct FieldFeedback {
    target: LocalId,
    next: FieldStamp,
    impulses: Vec<FieldImpulse>,
}

impl FieldSnapshot<'_> {
    pub fn feedback(&self, stamp: FieldStamp, target: &LocalId) -> AssetResult<FieldFeedback> {
        require(stamp == self.stamp, "stale field feedback")?;
        require(
            self.sources
                .iter()
                .any(|s| s.system == target && s.weight > 0.),
            "inactive feedback target",
        )?;
        let step = stamp.step.checked_add(1).ok_or(AssetError::Budget)?;
        Ok(FieldFeedback {
            target: target.clone(),
            next: FieldStamp { step, ..stamp },
            impulses: Vec::new(),
        })
    }
}

impl FieldFeedback {
    pub fn push(&mut self, impulse: FieldImpulse) -> AssetResult<()> {
        require(
            finite(impulse.point) && finite(impulse.impulse),
            "non-finite field impulse",
        )?;
        if self.impulses.len() >= MAX_PARTICLES {
            return Err(AssetError::Budget);
        }
        self.impulses.push(impulse);
        Ok(())
    }

    /// Consume before advancing the target to n+1. Late or misdirected batches expire.
    pub fn into_next_step(
        self,
        stamp: FieldStamp,
        target: &LocalId,
    ) -> AssetResult<Vec<FieldImpulse>> {
        require(
            self.next == stamp && self.target == *target,
            "expired field feedback",
        )?;
        Ok(self.impulses)
    }
}
