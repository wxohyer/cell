use crate::{RuntimeError, RuntimeErrorKind, RuntimeResult};
use blueprint::{EntryKey, InstanceHandle, NamedValues, Value};
use blueprint_definition::EventId;
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Debug)]
pub(crate) struct QueuedEvent {
    pub sequence: u64,
    pub target: InstanceHandle,
    pub event: EventId,
    pub values: Arc<NamedValues>,
    pub bytes: usize,
    pub entry_filter: Option<Vec<(usize, EntryKey)>>,
    pub group_last: Option<u64>,
}
#[derive(Default)]
pub(crate) struct EventQueue {
    pub events: VecDeque<QueuedEvent>,
    pub last_sequence: u64,
    pub bytes: usize,
}
pub(crate) struct EventQueueLimits {
    pub count: usize,
    pub event_bytes: usize,
    pub live_bytes: usize,
}
impl EventQueue {
    pub fn enqueue(
        &mut self,
        target: InstanceHandle,
        event: EventId,
        values: NamedValues,
        limits: EventQueueLimits,
        entry_filter: Option<Vec<(usize, EntryKey)>>,
    ) -> RuntimeResult<u64> {
        let bytes = values_bytes(&values)?
            .checked_add(entry_filter.as_ref().map_or(0, |filter| {
                filter
                    .len()
                    .saturating_mul(std::mem::size_of::<(usize, EntryKey)>())
            }))
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "event route size overflow")
            })?;
        if self.events.len() >= limits.count
            || bytes > limits.event_bytes
            || self
                .bytes
                .checked_add(bytes)
                .is_none_or(|v| v > limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "event queue capacity exceeded",
            ));
        }
        let sequence = self.last_sequence.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "event sequence exhausted")
        })?;
        self.events.push_back(QueuedEvent {
            sequence,
            target,
            event,
            values: Arc::new(values),
            bytes,
            entry_filter,
            group_last: None,
        });
        self.last_sequence = sequence;
        self.bytes += bytes;
        Ok(sequence)
    }
    pub fn pop(&mut self) -> Option<QueuedEvent> {
        let event = self.events.pop_front()?;
        self.bytes -= event.bytes;
        Some(event)
    }
    pub fn retain(&mut self, mut predicate: impl FnMut(&QueuedEvent) -> bool) {
        self.events.retain(|e| predicate(e));
        self.bytes = self.events.iter().map(|e| e.bytes).sum();
    }
}
pub(crate) fn value_bytes(value: &Value) -> RuntimeResult<usize> {
    blueprint::visit_value(value, Default::default(), |_| Ok(()))
        .map(|cost| cost.bytes)
        .map_err(|message| RuntimeError::new(RuntimeErrorKind::Budget, message))
}
pub(crate) fn values_bytes(values: &NamedValues) -> RuntimeResult<usize> {
    values.iter().try_fold(0usize, |n, (key, value)| {
        n.checked_add(std::mem::size_of_val(key))
            .and_then(|n| n.checked_add(value_bytes(value).ok()?))
            .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::Budget, "payload size overflow"))
    })
}
