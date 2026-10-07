//! Pure, platform-neutral scheduling for recovery batches and full project autosave.
//! The host supplies a monotonic millisecond clock and executes returned work off the input path.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AutosavePolicy {
    pub idle_ms: u64,
    pub max_wait_ms: u64,
    pub recovery_flush_ms: u64,
    pub recovery_batch_size: usize,
    pub retry_backoff_ms: u64,
}

impl Default for AutosavePolicy {
    fn default() -> Self {
        Self {
            idle_ms: 5_000,
            max_wait_ms: 60_000,
            recovery_flush_ms: 250,
            recovery_batch_size: 32,
            retry_backoff_ms: 5_000,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SessionAutosaveScheduler {
    policy: AutosavePolicy,
    latest_edit_seq: u64,
    saved_through_seq: u64,
    recovery_synced_seq: u64,
    first_dirty_at_ms: Option<u64>,
    last_edit_at_ms: Option<u64>,
    first_recovery_pending_at_ms: Option<u64>,
    recovery_pending_count: usize,
    save_in_flight: Option<u64>,
    recovery_in_flight: Option<u64>,
    retry_after_ms: Option<u64>,
}

impl SessionAutosaveScheduler {
    pub fn new(policy: AutosavePolicy) -> Self {
        Self::from_clean_cursor(policy, 0)
    }

    /// Attach to a session whose current cursor is already fully published and
    /// recovery-synced. A restored dirty session needs its actual saved/synced
    /// prefixes instead; it must not call this constructor to hide pending work.
    pub fn from_clean_cursor(policy: AutosavePolicy, seq: u64) -> Self {
        Self {
            policy,
            latest_edit_seq: seq,
            saved_through_seq: seq,
            recovery_synced_seq: seq,
            first_dirty_at_ms: None,
            last_edit_at_ms: None,
            first_recovery_pending_at_ms: None,
            recovery_pending_count: 0,
            save_in_flight: None,
            recovery_in_flight: None,
            retry_after_ms: None,
        }
    }

    /// Restore independently verified prefixes without hiding dirty accepted work.
    pub fn from_restored(
        policy: AutosavePolicy,
        latest: u64,
        saved: u64,
        recovery_synced: u64,
        now_ms: u64,
    ) -> Option<Self> {
        if saved > recovery_synced || recovery_synced > latest {
            return None;
        }
        let pending = usize::try_from(latest - recovery_synced).ok()?;
        Some(Self {
            policy,
            latest_edit_seq: latest,
            saved_through_seq: saved,
            recovery_synced_seq: recovery_synced,
            first_dirty_at_ms: (latest > saved).then_some(now_ms),
            last_edit_at_ms: (latest > saved).then_some(now_ms),
            first_recovery_pending_at_ms: (pending > 0).then_some(now_ms),
            recovery_pending_count: pending,
            save_in_flight: None,
            recovery_in_flight: None,
            retry_after_ms: None,
        })
    }

    pub fn accepted(&mut self, seq: u64, now_ms: u64) -> bool {
        if seq != self.latest_edit_seq.saturating_add(1) {
            return false;
        }
        if self.latest_edit_seq <= self.saved_through_seq {
            self.first_dirty_at_ms = Some(now_ms);
        }
        if self.latest_edit_seq <= self.recovery_synced_seq {
            self.first_recovery_pending_at_ms = Some(now_ms);
        }
        self.latest_edit_seq = seq;
        self.last_edit_at_ms = Some(now_ms);
        self.recovery_pending_count = self.recovery_pending_count.saturating_add(1);
        true
    }

    /// The caller must atomically freeze `through_seq` before starting background publication.
    pub fn take_save_due(&mut self, now_ms: u64, interaction_active: bool) -> Option<u64> {
        if interaction_active
            || self.save_in_flight.is_some()
            || self.latest_edit_seq <= self.saved_through_seq
            || self
                .retry_after_ms
                .is_some_and(|deadline| now_ms < deadline)
        {
            return None;
        }
        let idle = self
            .last_edit_at_ms
            .is_some_and(|last| now_ms.saturating_sub(last) >= self.policy.idle_ms);
        let maximum = self
            .first_dirty_at_ms
            .is_some_and(|first| now_ms.saturating_sub(first) >= self.policy.max_wait_ms);
        if !(idle || maximum) {
            return None;
        }
        self.save_in_flight = Some(self.latest_edit_seq);
        self.save_in_flight
    }

    pub fn saved(&mut self, through_seq: u64, now_ms: u64) -> bool {
        if self.save_in_flight != Some(through_seq) {
            return false;
        }
        self.save_in_flight = None;
        self.saved_through_seq = self.saved_through_seq.max(through_seq);
        self.retry_after_ms = None;
        self.first_dirty_at_ms = (self.latest_edit_seq > self.saved_through_seq).then_some(now_ms);
        true
    }

    pub fn save_failed(&mut self, through_seq: u64, now_ms: u64) -> bool {
        if self.save_in_flight != Some(through_seq) {
            return false;
        }
        self.save_in_flight = None;
        self.retry_after_ms = Some(now_ms.saturating_add(self.policy.retry_backoff_ms));
        true
    }

    /// A manual Save All can publish without a scheduler-issued save ticket.
    /// Only the frozen prefix becomes durable; newer edits still need recovery.
    pub fn published(&mut self, through_seq: u64, now_ms: u64) -> bool {
        if through_seq > self.latest_edit_seq || through_seq < self.saved_through_seq {
            return false;
        }
        self.saved_through_seq = through_seq;
        if self.save_in_flight.is_some_and(|seq| seq <= through_seq) {
            self.save_in_flight = None;
        }
        self.recovery_synced_seq = self.recovery_synced_seq.max(through_seq);
        if self
            .recovery_in_flight
            .is_some_and(|seq| seq <= through_seq)
        {
            self.recovery_in_flight = None;
        }
        self.recovery_pending_count = usize::try_from(
            self.latest_edit_seq
                .saturating_sub(self.recovery_synced_seq),
        )
        .unwrap_or(usize::MAX);
        self.first_recovery_pending_at_ms = (self.recovery_pending_count > 0).then_some(now_ms);
        self.first_dirty_at_ms = (self.latest_edit_seq > through_seq).then_some(now_ms);
        self.retry_after_ms = None;
        true
    }

    pub fn take_recovery_due(&mut self, now_ms: u64) -> Option<u64> {
        if self.recovery_in_flight.is_some() || self.latest_edit_seq <= self.recovery_synced_seq {
            return None;
        }
        let time_due = self
            .first_recovery_pending_at_ms
            .is_some_and(|first| now_ms.saturating_sub(first) >= self.policy.recovery_flush_ms);
        if !time_due && self.recovery_pending_count < self.policy.recovery_batch_size {
            return None;
        }
        self.recovery_in_flight = Some(self.latest_edit_seq);
        self.recovery_in_flight
    }

    pub fn recovery_synced(&mut self, through_seq: u64, now_ms: u64) -> bool {
        if self.recovery_in_flight != Some(through_seq) {
            return false;
        }
        self.recovery_in_flight = None;
        self.recovery_synced_seq = self.recovery_synced_seq.max(through_seq);
        if self.latest_edit_seq > through_seq {
            self.first_recovery_pending_at_ms = Some(now_ms);
            self.recovery_pending_count =
                usize::try_from(self.latest_edit_seq - through_seq).unwrap_or(usize::MAX);
        } else {
            self.first_recovery_pending_at_ms = None;
            self.recovery_pending_count = 0;
        }
        true
    }

    pub fn recovery_failed(&mut self, through_seq: u64, now_ms: u64) -> bool {
        if self.recovery_in_flight != Some(through_seq) {
            return false;
        }
        self.recovery_in_flight = None;
        self.first_recovery_pending_at_ms = Some(now_ms);
        self.recovery_pending_count = 0;
        true
    }

    pub fn saved_through_seq(&self) -> u64 {
        self.saved_through_seq
    }
    pub fn recovery_synced_seq(&self) -> u64 {
        self.recovery_synced_seq
    }
    pub fn latest_edit_seq(&self) -> u64 {
        self.latest_edit_seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_synced_edits_are_dirty_until_published() {
        let mut clock =
            SessionAutosaveScheduler::from_restored(AutosavePolicy::default(), 19, 11, 19, 1000)
                .unwrap();
        assert_eq!(clock.saved_through_seq(), 11);
        assert_eq!(clock.recovery_synced_seq(), 19);
        assert_eq!(clock.take_recovery_due(2000), None);
        assert_eq!(clock.take_save_due(5999, false), None);
        assert_eq!(clock.take_save_due(6000, false), Some(19));
        assert!(clock.accepted(20, 6001));
        assert!(clock.saved(19, 6010));
        assert_eq!(clock.take_recovery_due(6251), Some(20));
    }

    #[test]
    fn restored_unsynced_suffix_and_invalid_prefixes_are_not_hidden() {
        let policy = AutosavePolicy::default();
        let mut clock = SessionAutosaveScheduler::from_restored(policy, 22, 10, 20, 1000).unwrap();
        assert_eq!(clock.take_recovery_due(1249), None);
        assert_eq!(clock.take_recovery_due(1250), Some(22));
        assert!(SessionAutosaveScheduler::from_restored(policy, 20, 21, 20, 0).is_none());
        assert!(SessionAutosaveScheduler::from_restored(policy, 20, 5, 21, 0).is_none());
        assert!(SessionAutosaveScheduler::from_restored(policy, 20, 19, 18, 0).is_none());
    }

    #[test]
    fn clean_cursor_baseline_starts_after_existing_published_sequence() {
        let mut clock = SessionAutosaveScheduler::from_clean_cursor(AutosavePolicy::default(), 12);
        assert_eq!(clock.saved_through_seq(), 12);
        assert_eq!(clock.recovery_synced_seq(), 12);
        assert!(clock.accepted(13, 1_000));
        assert_eq!(clock.latest_edit_seq(), 13);
        assert_eq!(clock.take_recovery_due(1_249), None);
        assert_eq!(clock.take_recovery_due(1_250), Some(13));
    }

    #[test]
    fn manual_publication_confirms_only_frozen_prefix() {
        let mut clock = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(clock.accepted(1, 100));
        assert!(clock.accepted(2, 200));
        assert!(clock.published(1, 300));
        assert_eq!(clock.saved_through_seq(), 1);
        assert_eq!(clock.latest_edit_seq(), 2);
        assert_eq!(clock.recovery_synced_seq(), 1);
        assert_eq!(clock.take_recovery_due(550), Some(2));
    }

    #[test]
    fn publication_retires_an_older_recovery_flush_without_reopening_dirty_state() {
        let mut clock = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(clock.accepted(1, 0));
        assert_eq!(clock.take_recovery_due(250), Some(1));
        assert!(clock.published(1, 300));
        assert!(
            !clock.recovery_synced(1, 301),
            "late old-Head receipt has no new authority"
        );
        assert_eq!(clock.recovery_synced_seq(), 1);
        assert_eq!(clock.take_recovery_due(1_000), None);
    }

    #[test]
    fn idle_and_maximum_saves_freeze_only_confirmed_seq() {
        let mut clock = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(clock.accepted(1, 0));
        assert_eq!(clock.take_save_due(4_999, false), None);
        assert_eq!(clock.take_save_due(5_000, true), None);
        assert_eq!(clock.take_save_due(5_000, false), Some(1));
        assert!(clock.accepted(2, 5_001));
        assert_eq!(
            clock.take_save_due(65_000, false),
            None,
            "one save at a time"
        );
        assert!(clock.saved(1, 5_200));
        assert_eq!(clock.saved_through_seq(), 1);
        assert_eq!(clock.take_save_due(10_000, false), None);
        assert_eq!(clock.take_save_due(10_001, false), Some(2));
        assert!(clock.save_failed(2, 10_050));
        assert_eq!(clock.take_save_due(15_049, false), None);
        assert_eq!(clock.take_save_due(15_050, false), Some(2));

        let mut continuous = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(continuous.accepted(1, 0));
        assert!(continuous.accepted(2, 59_900));
        assert_eq!(continuous.take_save_due(60_000, true), None);
        assert_eq!(continuous.take_save_due(60_000, false), Some(2));
    }

    #[test]
    fn recovery_batches_do_not_mark_later_edits_as_synced() {
        let mut clock = SessionAutosaveScheduler::new(AutosavePolicy::default());
        assert!(clock.accepted(1, 100));
        assert_eq!(clock.take_recovery_due(349), None);
        assert_eq!(clock.take_recovery_due(350), Some(1));
        assert!(clock.accepted(2, 351));
        assert!(clock.recovery_synced(1, 360));
        assert_eq!(clock.recovery_synced_seq(), 1);
        assert_eq!(clock.take_recovery_due(609), None);
        assert_eq!(clock.take_recovery_due(610), Some(2));
        assert!(clock.recovery_failed(2, 611));
        assert_eq!(clock.take_recovery_due(860), None);
        assert_eq!(clock.take_recovery_due(861), Some(2));
    }
}
