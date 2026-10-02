//! Process-shared structured output. No author state, VM ownership or stdio interception.
use blueprint::{OwnerHandle, RunId, SourceLocation};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, OnceLock, TryLockError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputKind {
    Session,
    Print,
    Error,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputLevel {
    Info,
    Error,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputOrigin {
    Ui,
    Scene,
    Blueprint,
    Application,
}
impl OutputOrigin {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Ui => "UI",
            Self::Scene => "Scene",
            Self::Blueprint => "Blueprint",
            Self::Application => "应用",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputSource {
    pub origin: OutputOrigin,
    pub asset: Option<db::AssetId>,
    /// Frozen display name, never looked up through the currently selected document.
    pub display_name: String,
}
impl Default for OutputSource {
    fn default() -> Self {
        Self {
            origin: OutputOrigin::Application,
            asset: None,
            display_name: "Cell Editor".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputRecord {
    pub sequence: u64,
    pub timestamp_millis: u64,
    pub kind: OutputKind,
    pub level: OutputLevel,
    pub run: Option<RunId>,
    pub owner: Option<OwnerHandle>,
    pub source: Option<SourceLocation>,
    pub origin: OutputSource,
    pub text: String,
    pub truncated: bool,
}
impl OutputRecord {
    pub(crate) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.text.len() + self.origin.display_name.len()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OutputDraft {
    pub kind: OutputKind,
    pub run: Option<RunId>,
    pub owner: Option<OwnerHandle>,
    pub source: Option<SourceLocation>,
    pub origin: OutputSource,
    pub text: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OutputLimits {
    pub retained_records: usize,
    pub retained_bytes: usize,
    pub queued_records: usize,
    pub queued_bytes: usize,
    pub text_bytes: usize,
    pub consume_batch: usize,
}
impl Default for OutputLimits {
    fn default() -> Self {
        Self {
            retained_records: 16_384,
            retained_bytes: 32 * 1024 * 1024,
            queued_records: 16_384,
            queued_bytes: 16 * 1024 * 1024,
            text_bytes: 16 * 1024,
            consume_batch: 256,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OutputStats {
    pub generation: u64,
    pub retained_records: usize,
    pub retained_bytes: usize,
    pub queued_records: usize,
    pub queued_bytes: usize,
    pub accepted: u64,
    pub evicted: u64,
    pub evicted_errors: u64,
    pub truncated: u64,
    pub dropped: u64,
    pub dropped_errors: u64,
    pub contention_dropped: u64,
}

struct Store {
    pending: VecDeque<Arc<OutputRecord>>,
    records: VecDeque<Arc<OutputRecord>>,
    next_sequence: u64,
    stats: OutputStats,
}
pub(crate) struct OutputService {
    limits: OutputLimits,
    store: Mutex<Store>,
    generation: AtomicU64,
    pending_count: AtomicUsize,
    contention_dropped: AtomicU64,
    contention_errors: AtomicU64,
    wake: Mutex<Option<eui_winit::HostWaker>>,
}
impl OutputService {
    pub(crate) fn global() -> Arc<Self> {
        static SERVICE: OnceLock<Arc<OutputService>> = OnceLock::new();
        SERVICE
            .get_or_init(|| Arc::new(Self::new(OutputLimits::default())))
            .clone()
    }
    pub(crate) fn new(limits: OutputLimits) -> Self {
        assert!(
            limits.retained_records > 0 && limits.queued_records > 0 && limits.consume_batch > 0
        );
        assert!(
            limits.text_bytes >= 64
                && limits.retained_bytes >= limits.text_bytes + 2048
                && limits.queued_bytes >= limits.text_bytes + 2048
        );
        Self {
            limits,
            store: Mutex::new(Store {
                pending: VecDeque::new(),
                records: VecDeque::new(),
                next_sequence: 1,
                stats: OutputStats::default(),
            }),
            generation: AtomicU64::new(0),
            pending_count: AtomicUsize::new(0),
            contention_dropped: AtomicU64::new(0),
            contention_errors: AtomicU64::new(0),
            wake: Mutex::new(None),
        }
    }
    pub(crate) fn limits(&self) -> OutputLimits {
        self.limits
    }
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
    pub(crate) fn has_pending(&self) -> bool {
        self.pending_count.load(Ordering::Acquire) > 0
    }
    pub(crate) fn set_waker(&self, wake: Option<eui_winit::HostWaker>) {
        *self.wake.lock().unwrap_or_else(|error| error.into_inner()) = wake;
    }
    fn notify(&self) {
        let wake = match self.wake.try_lock() {
            Ok(wake) => wake.clone(),
            Err(TryLockError::Poisoned(error)) => error.into_inner().clone(),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Nonblocking producer. Overflow and lock contention are explicitly observable,
    /// including error loss; protocol streams are never part of this transport.
    pub(crate) fn publish(&self, mut draft: OutputDraft) -> Option<u64> {
        let is_error = draft.kind == OutputKind::Error;
        let (text, truncated) = bounded_text(&draft.text, self.limits.text_bytes);
        draft.origin.display_name = bounded_text(&draft.origin.display_name, 512).0;
        let mut store = match self.store.try_lock() {
            Ok(store) => store,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => {
                self.contention_dropped.fetch_add(1, Ordering::Relaxed);
                if is_error {
                    self.contention_errors.fetch_add(1, Ordering::Relaxed);
                }
                self.generation.fetch_add(1, Ordering::Release);
                self.notify();
                return None;
            }
        };
        let sequence = store.next_sequence;
        let Some(next) = sequence.checked_add(1) else {
            store.stats.dropped = store.stats.dropped.saturating_add(1);
            if is_error {
                store.stats.dropped_errors = store.stats.dropped_errors.saturating_add(1);
            }
            self.changed(&mut store);
            drop(store);
            self.notify();
            return None;
        };
        let record = Arc::new(OutputRecord {
            sequence,
            timestamp_millis: web_time::SystemTime::now()
                .duration_since(web_time::SystemTime::UNIX_EPOCH)
                .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
                .unwrap_or(0),
            kind: draft.kind,
            level: if is_error {
                OutputLevel::Error
            } else {
                OutputLevel::Info
            },
            run: draft.run,
            owner: draft.owner,
            source: draft.source,
            origin: draft.origin,
            text,
            truncated,
        });
        let bytes = record.retained_bytes();
        if bytes > self.limits.queued_bytes || bytes > self.limits.retained_bytes {
            store.stats.dropped = store.stats.dropped.saturating_add(1);
            if is_error {
                store.stats.dropped_errors = store.stats.dropped_errors.saturating_add(1);
            }
            self.changed(&mut store);
            drop(store);
            self.notify();
            return None;
        }
        while store.pending.len() >= self.limits.queued_records
            || store.stats.queued_bytes + bytes > self.limits.queued_bytes
        {
            // Error producers keep a recent error by preferring an ordinary queued record.
            // The bounded probe avoids an unbounded scan on a rendering-thread producer.
            let remove = if is_error {
                store
                    .pending
                    .iter()
                    .take(256)
                    .position(|record| record.kind != OutputKind::Error)
                    .unwrap_or(0)
            } else {
                0
            };
            let old = store
                .pending
                .remove(remove)
                .expect("full output queue has a record");
            store.stats.queued_bytes -= old.retained_bytes();
            store.stats.dropped = store.stats.dropped.saturating_add(1);
            if old.kind == OutputKind::Error {
                store.stats.dropped_errors = store.stats.dropped_errors.saturating_add(1);
            }
        }
        store.next_sequence = next;
        store.stats.accepted = store.stats.accepted.saturating_add(1);
        store.stats.truncated = store.stats.truncated.saturating_add(u64::from(truncated));
        store.stats.queued_bytes += bytes;
        store.pending.push_back(record);
        store.stats.queued_records = store.pending.len();
        self.pending_count
            .store(store.pending.len(), Ordering::Release);
        self.changed(&mut store);
        drop(store);
        self.notify();
        Some(sequence)
    }

    /// A UI pass consumes one bounded batch. Hidden views use the same collection hook.
    pub(crate) fn collect(&self) -> usize {
        let mut store = self.store.lock().unwrap_or_else(|error| error.into_inner());
        let count = self.limits.consume_batch.min(store.pending.len());
        for _ in 0..count {
            let record = store.pending.pop_front().unwrap();
            let bytes = record.retained_bytes();
            store.stats.queued_bytes -= bytes;
            store.stats.retained_bytes += bytes;
            store.records.push_back(record);
            while store.records.len() > self.limits.retained_records
                || store.stats.retained_bytes > self.limits.retained_bytes
            {
                let old = store.records.pop_front().unwrap();
                store.stats.retained_bytes -= old.retained_bytes();
                store.stats.evicted = store.stats.evicted.saturating_add(1);
                if old.kind == OutputKind::Error {
                    store.stats.evicted_errors = store.stats.evicted_errors.saturating_add(1);
                }
            }
        }
        store.stats.retained_records = store.records.len();
        store.stats.queued_records = store.pending.len();
        self.pending_count
            .store(store.pending.len(), Ordering::Release);
        if count > 0 {
            self.changed(&mut store);
        }
        drop(store);
        if count > 0 {
            self.notify();
        }
        count
    }
    pub(crate) fn snapshot(&self) -> (VecDeque<Arc<OutputRecord>>, OutputStats) {
        let store = self.store.lock().unwrap_or_else(|error| error.into_inner());
        (store.records.clone(), self.complete_stats(store.stats))
    }
    pub(crate) fn stats(&self) -> OutputStats {
        let store = self.store.lock().unwrap_or_else(|error| error.into_inner());
        self.complete_stats(store.stats)
    }
    pub(crate) fn clear(&self) {
        let mut store = self.store.lock().unwrap_or_else(|error| error.into_inner());
        store.pending.clear();
        store.records.clear();
        store.stats.queued_records = 0;
        store.stats.queued_bytes = 0;
        store.stats.retained_records = 0;
        store.stats.retained_bytes = 0;
        self.pending_count.store(0, Ordering::Release);
        self.changed(&mut store);
        drop(store);
        self.notify();
    }
    fn complete_stats(&self, mut stats: OutputStats) -> OutputStats {
        stats.generation = self.generation();
        stats.contention_dropped = self.contention_dropped.load(Ordering::Relaxed);
        stats.dropped = stats.dropped.saturating_add(stats.contention_dropped);
        stats.dropped_errors = stats
            .dropped_errors
            .saturating_add(self.contention_errors.load(Ordering::Relaxed));
        stats
    }
    fn changed(&self, store: &mut Store) {
        store.stats.generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
    }
}

pub(crate) fn bounded_text(text: &str, limit: usize) -> (String, bool) {
    const MARKER: &str = "\n[内容过长，已截断]";
    if text.len() <= limit {
        return (text.into(), false);
    }
    let mut end = limit.saturating_sub(MARKER.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}{MARKER}", &text[..end]), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    fn draft(index: usize, kind: OutputKind) -> OutputDraft {
        OutputDraft {
            kind,
            run: None,
            owner: None,
            source: None,
            origin: OutputSource {
                origin: OutputOrigin::Ui,
                asset: None,
                display_name: "Frozen UI.eui".into(),
            },
            text: format!("numbered output {index:05}"),
        }
    }
    #[test]
    fn ten_thousand_records_are_retained_in_monotonic_bounded_batches() {
        let service = OutputService::new(Default::default());
        let asset = cell_id::SystemIdGenerator.generate::<db::AssetId>();
        for index in 0..10_000 {
            let mut entry = draft(index, OutputKind::Print);
            entry.origin.asset = Some(asset);
            assert!(service.publish(entry).is_some());
        }
        assert_eq!(service.stats().queued_records, 10_000);
        let mut batches = 0;
        while service.has_pending() {
            assert!(service.collect() <= 256);
            batches += 1;
        }
        let (rows, stats) = service.snapshot();
        assert_eq!(rows.len(), 10_000);
        assert_eq!(batches, 40);
        for (index, record) in rows.iter().enumerate() {
            assert_eq!(record.sequence, index as u64 + 1);
            assert_eq!(record.text, format!("numbered output {index:05}"));
            assert_eq!(record.origin.asset, Some(asset));
            assert_eq!(record.origin.display_name, "Frozen UI.eui");
            assert!(record.timestamp_millis > 0);
        }
        assert_eq!(stats.dropped, 0);
        assert_eq!(stats.evicted, 0);
        assert!(stats.retained_bytes <= service.limits.retained_bytes);
        println!(
            "output-service 10000 records: batches={batches}, stored_payload_bytes={}, queued_payload_bytes={}",
            stats.retained_bytes, stats.queued_bytes
        );
    }
    #[test]
    fn concurrent_sources_share_sequences_and_report_every_rejected_submission() {
        let service = Arc::new(OutputService::new(Default::default()));
        let workers = (0..4)
            .map(|worker| {
                let service = service.clone();
                std::thread::spawn(move || {
                    let mut accepted = 0;
                    for index in 0..500 {
                        let mut draft = draft(index, OutputKind::Print);
                        draft.origin.origin = if worker % 2 == 0 {
                            OutputOrigin::Ui
                        } else {
                            OutputOrigin::Scene
                        };
                        draft.origin.display_name = format!("source {worker}");
                        accepted += usize::from(service.publish(draft).is_some());
                    }
                    accepted
                })
            })
            .collect::<Vec<_>>();
        let accepted = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .sum::<usize>();
        while service.has_pending() {
            service.collect();
        }
        let (rows, stats) = service.snapshot();
        assert_eq!(rows.len(), accepted);
        assert_eq!(stats.accepted + stats.dropped, 2_000);
        assert_eq!(stats.dropped, stats.contention_dropped);
        assert!(
            rows.iter()
                .zip(rows.iter().skip(1))
                .all(|(first, next)| first.sequence < next.sequence)
        );
        assert!(
            rows.iter()
                .all(|record| record.origin.display_name.starts_with("source "))
        );
    }
    #[test]
    fn overflow_utf8_truncation_and_contention_errors_are_visible() {
        let limits = OutputLimits {
            retained_records: 3,
            retained_bytes: 8192,
            queued_records: 2,
            queued_bytes: 4096,
            text_bytes: 64,
            consume_batch: 1,
        };
        let service = OutputService::new(limits);
        service.publish(draft(1, OutputKind::Print));
        service.publish(draft(2, OutputKind::Error));
        service.publish(draft(3, OutputKind::Print));
        service.publish(draft(4, OutputKind::Error));
        assert_eq!(service.stats().dropped, 2);
        assert_eq!(service.stats().dropped_errors, 0);
        let guard = service.store.lock().unwrap();
        assert!(service.publish(draft(5, OutputKind::Error)).is_none());
        drop(guard);
        assert_eq!(service.stats().dropped_errors, 1);
        assert_eq!(service.stats().contention_dropped, 1);
        assert_eq!(service.collect(), 1);
        let mut long = draft(6, OutputKind::Error);
        long.text = "测试错误🙂".repeat(100);
        service.publish(long);
        while service.has_pending() {
            service.collect();
        }
        let (rows, stats) = service.snapshot();
        assert!(rows.back().unwrap().truncated);
        assert!(rows.back().unwrap().text.ends_with("[内容过长，已截断]"));
        assert!(rows.back().unwrap().text.len() <= limits.text_bytes);
        assert_eq!(stats.truncated, 1);
        for index in 7..17 {
            service.publish(draft(index, OutputKind::Print));
            service.collect();
        }
        assert_eq!(service.stats().retained_records, 3);
        assert!(service.stats().evicted_errors > 0);
        assert!(service.stats().retained_bytes <= limits.retained_bytes);
    }
    #[test]
    fn clear_keeps_sequence_identity_and_wakes_sleeping_host_without_reentrancy_lock() {
        let service = Arc::new(OutputService::new(Default::default()));
        let wake_count = Arc::new(AtomicUsize::new(0));
        let callback_count = wake_count.clone();
        let weak = Arc::downgrade(&service);
        service.set_waker(Some(Arc::new(move || {
            callback_count.fetch_add(1, Ordering::Relaxed);
            if let Some(service) = weak.upgrade() {
                let _ = service.stats();
            }
        })));
        let first = service.publish(draft(1, OutputKind::Print)).unwrap();
        service.collect();
        service.clear();
        let next = service.publish(draft(2, OutputKind::Print)).unwrap();
        assert!(next > first);
        assert!(wake_count.load(Ordering::Relaxed) >= 4);
        service.collect();
        assert_eq!(service.snapshot().0.len(), 1);
    }
}
