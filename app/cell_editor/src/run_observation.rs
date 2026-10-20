//! Bounded derived observation of original runtime messages, never an execution log.
//! Hosts push borrowed messages at their existing consumption point; the original
//! Screen/Console sinks, runtime, author Session and receipt authority stay unchanged.
use crate::automation::{BridgeError, DebugSource, debug_protocol::DebugScope};
use blueprint::{EffectCallId, RuntimeMessage, RuntimeMessageChannel};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;

pub const RUN_OUTPUT_WINDOW_SCHEMA_ID: &str = "cell.run_output_window";
pub const RUN_OUTPUT_WINDOW_SCHEMA_VERSION: u32 = 1;
pub const RUN_OUTPUT_MAX_RECORDS: usize = 256;
pub const RUN_OUTPUT_MAX_BYTES: usize = 256 * 1024;
pub const RUN_OUTPUT_MAX_RECORD_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutputChannel {
    Screen,
    Console,
}
impl From<RuntimeMessageChannel> for RunOutputChannel {
    fn from(value: RuntimeMessageChannel) -> Self {
        match value {
            RuntimeMessageChannel::Screen => Self::Screen,
            RuntimeMessageChannel::Console => Self::Console,
        }
    }
}

/// Exact typed projection of EffectCallId; no display-string identity or text dedup.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunOutputCall {
    pub invocation: blueprint::InvocationId,
    pub frame: blueprint::FrameId,
    pub node: blueprint::NodeId,
    pub ordinal: u64,
}
impl From<&EffectCallId> for RunOutputCall {
    fn from(value: &EffectCallId) -> Self {
        Self {
            invocation: value.invocation,
            frame: value.frame,
            node: value.node.clone(),
            ordinal: value.ordinal,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunOutputRecord {
    pub sequence: u64,
    pub scope: DebugScope,
    pub call: RunOutputCall,
    pub source: DebugSource,
    pub channel: RunOutputChannel,
    pub text: String,
}
impl RunOutputRecord {
    fn validate_identity(&self, run: blueprint::RunId) -> Result<(), BridgeError> {
        if self.scope.run != run || self.call.invocation != self.scope.invocation {
            return Err(invalid(
                "output record belongs to a different run/invocation",
            ));
        }
        let scope: blueprint::InvocationScope = self.scope.into();
        scope
            .validate()
            .map_err(|_| invalid("output record scope has inconsistent owner/instance identity"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunOutputWindowSnapshot {
    #[serde(deserialize_with = "schema_id")]
    pub schema_id: String,
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub run: blueprint::RunId,
    pub epoch: String,
    pub first_sequence: u64,
    pub next_sequence: u64,
    pub dropped: u64,
    pub saturated: bool,
    pub retained_bytes: usize,
    pub records: Vec<RunOutputRecord>,
}
fn schema_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if value != RUN_OUTPUT_WINDOW_SCHEMA_ID {
        return Err(serde::de::Error::custom(
            "unsupported run output window identity",
        ));
    }
    Ok(value)
}
fn schema_version<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if value != RUN_OUTPUT_WINDOW_SCHEMA_VERSION {
        return Err(serde::de::Error::custom(
            "unsupported run output window version",
        ));
    }
    Ok(value)
}
fn invalid(message: &str) -> BridgeError {
    BridgeError::new("invalid_request", message)
}

impl RunOutputWindowSnapshot {
    /// Verify bounded codec, exact record identities, ordering and explicit loss.
    /// Sequence gaps include evictions, oversized records and malformed original
    /// identities; they cannot be interpreted as evidence that an output was absent.
    pub fn validate(&self) -> Result<(), BridgeError> {
        if self.schema_id != RUN_OUTPUT_WINDOW_SCHEMA_ID
            || self.schema_version != RUN_OUTPUT_WINDOW_SCHEMA_VERSION
        {
            return Err(BridgeError::unsupported(
                "run output window header mismatch",
            ));
        }
        let epoch = uuid::Uuid::parse_str(&self.epoch)
            .map_err(|_| invalid("output epoch must be a canonical nonzero UUID"))?;
        if epoch.is_nil() || epoch.to_string() != self.epoch {
            return Err(invalid("output epoch must be a canonical nonzero UUID"));
        }
        if self.records.len() > RUN_OUTPUT_MAX_RECORDS || self.retained_bytes > RUN_OUTPUT_MAX_BYTES
        {
            return Err(invalid(
                "output window exceeds its declared fixed resource budget",
            ));
        }
        if self.first_sequence
            != self
                .records
                .first()
                .map_or(self.next_sequence, |record| record.sequence)
        {
            return Err(invalid(
                "first_sequence does not identify the first retained record or empty-window tail",
            ));
        }
        let retained = u64::try_from(self.records.len())
            .map_err(|_| invalid("invalid output record count"))?;
        let missing = self
            .next_sequence
            .checked_sub(retained)
            .ok_or_else(|| invalid("output count exceeds allocated sequence range"))?;
        if (!self.saturated
            && (self.next_sequence == u64::MAX
                || self.dropped == u64::MAX
                || self.dropped != missing))
            || (self.saturated && (self.next_sequence != u64::MAX || self.dropped < missing))
        {
            return Err(invalid(
                "output loss counters do not match the sequence range/saturation state",
            ));
        }
        let mut previous = None;
        let mut bytes = 0usize;
        for record in &self.records {
            record.validate_identity(self.run)?;
            if record.sequence >= self.next_sequence
                || previous.is_some_and(|sequence| record.sequence <= sequence)
            {
                return Err(invalid("output sequence order/range is invalid"));
            }
            previous = Some(record.sequence);
            let encoded =
                crate::automation::protocol::encode_bounded(record, RUN_OUTPUT_MAX_RECORD_BYTES)?;
            bytes = bytes
                .checked_add(encoded.len())
                .ok_or_else(|| invalid("output retained byte count overflow"))?;
        }
        if bytes != self.retained_bytes {
            return Err(invalid(
                "retained_bytes differs from complete encoded record sizes",
            ));
        }
        Ok(())
    }
}

pub struct RunOutputWindow {
    run: blueprint::RunId,
    epoch: String,
    next_sequence: u64,
    dropped: u64,
    saturated: bool,
    retained_bytes: usize,
    records: VecDeque<(RunOutputRecord, usize)>,
}
impl RunOutputWindow {
    pub fn new(run: blueprint::RunId) -> Self {
        Self {
            run,
            epoch: uuid::Uuid::new_v4().to_string(),
            next_sequence: 0,
            dropped: 0,
            saturated: false,
            retained_bytes: 0,
            records: VecDeque::new(),
        }
    }
    fn drop_one(&mut self) {
        match self.dropped.checked_add(1) {
            Some(next) => {
                self.dropped = next;
                self.saturated |= next == u64::MAX;
            }
            None => self.saturated = true,
        }
    }
    /// Borrow one original message without consuming it or changing either sink.
    /// Foreign runs are outside this window. Every same-run message allocates its
    /// sequence before validation/size checks, including records that must be lost.
    pub fn push(&mut self, message: &RuntimeMessage) {
        if message.scope.run != self.run {
            return;
        }
        let sequence = self.next_sequence;
        let Some(next) = sequence.checked_add(1) else {
            self.saturated = true;
            self.drop_one();
            return;
        };
        self.next_sequence = next;
        self.saturated |= next == u64::MAX;
        // UTF-8 bytes alone already exceed the complete encoded-record budget.
        if message.text.len() > RUN_OUTPUT_MAX_RECORD_BYTES {
            self.drop_one();
            return;
        }
        let record = RunOutputRecord {
            sequence,
            scope: message.scope.into(),
            call: (&message.call).into(),
            source: message.source.clone().into(),
            channel: message.channel.into(),
            text: message.text.clone(),
        };
        if record.validate_identity(self.run).is_err() {
            self.drop_one();
            return;
        }
        let Ok(encoded) =
            crate::automation::protocol::encode_bounded(&record, RUN_OUTPUT_MAX_RECORD_BYTES)
        else {
            self.drop_one();
            return;
        };
        let bytes = encoded.len();
        while self.records.len() >= RUN_OUTPUT_MAX_RECORDS
            || self.retained_bytes.saturating_add(bytes) > RUN_OUTPUT_MAX_BYTES
        {
            let Some((_, old_bytes)) = self.records.pop_front() else {
                self.drop_one();
                return;
            };
            self.retained_bytes -= old_bytes;
            self.drop_one();
        }
        self.retained_bytes += bytes;
        self.records.push_back((record, bytes));
    }
    /// A stable non-consuming copy. Repeated observation never re-drains outputs.
    pub fn snapshot(&self) -> RunOutputWindowSnapshot {
        RunOutputWindowSnapshot {
            schema_id: RUN_OUTPUT_WINDOW_SCHEMA_ID.into(),
            schema_version: RUN_OUTPUT_WINDOW_SCHEMA_VERSION,
            run: self.run,
            epoch: self.epoch.clone(),
            first_sequence: self
                .records
                .front()
                .map_or(self.next_sequence, |v| v.0.sequence),
            next_sequence: self.next_sequence,
            dropped: self.dropped,
            saturated: self.saturated,
            retained_bytes: self.retained_bytes,
            records: self
                .records
                .iter()
                .map(|(record, _)| record.clone())
                .collect(),
        }
    }
}

/// Describe the actual immutable freezer result, never the current author state.
pub(crate) fn frozen_source(input: &crate::run_input::FrozenRunInput) -> Value {
    use crate::run_input::RunReadPolicy;
    let policy = match input.policy {
        RunReadPolicy::ConfirmedAuthor => "ConfirmedAuthor",
        RunReadPolicy::SavedPublished => "SavedPublished",
    };
    json!({"policy":policy,"published_revision":input.project_revision,"project":input.project,
        "author_cursor":input.author_cursor,"fingerprint":input.fingerprint,"asset_count":input.assets.len(),"root_asset":input.root.asset})
}

/// Existing stable diagnostics shared by GUI and Headless. Messages and fields
/// remain redacted; no severity scale is invented from unrelated kernel states.
pub(crate) fn diagnostic_value(error: &cell_runtime::RuntimeError) -> Value {
    use cell_runtime::RuntimeErrorKind;
    let kind = match error.kind {
        RuntimeErrorKind::InvalidLimits => "invalid_limits",
        RuntimeErrorKind::InvalidHandle => "invalid_handle",
        RuntimeErrorKind::NotReady => "not_ready",
        RuntimeErrorKind::TypeMismatch => "type_mismatch",
        RuntimeErrorKind::Budget => "budget",
        RuntimeErrorKind::Stopped => "stopped",
        RuntimeErrorKind::Paused => "paused",
        RuntimeErrorKind::UnknownEntry => "unknown_entry",
        RuntimeErrorKind::Clock => "clock",
        RuntimeErrorKind::Host => "host",
        RuntimeErrorKind::Protocol => "protocol",
    };
    let library = error.library_error.as_deref().map(|library| {
        use blueprint::LibraryCallErrorKind;
        let kind = match library.kind {
            LibraryCallErrorKind::Unavailable => "unavailable",
            LibraryCallErrorKind::Permission => "permission",
            LibraryCallErrorKind::Input => "input",
            LibraryCallErrorKind::Business => "business",
            LibraryCallErrorKind::Budget => "budget",
            LibraryCallErrorKind::Trap => "trap",
            LibraryCallErrorKind::Timeout => "timeout",
            LibraryCallErrorKind::Cancelled => "cancelled",
            LibraryCallErrorKind::Output => "output",
            LibraryCallErrorKind::Protocol => "protocol",
        };
        json!({"kind":kind,"code":library.code,"message_redacted":true,"field_redacted":true,
            "source":library.source.clone().map(DebugSource::from)})
    });
    json!({"kind":kind,"message_redacted":true,"library_error":library,
        "scope":error.scope.as_deref().copied().map(DebugScope::from),"source":error.source.as_deref().cloned().map(DebugSource::from)})
}

/// Preserve the original GUI/raw spelling while exposing the shared typed kind.
pub(crate) fn gui_diagnostic_value(error: &cell_runtime::RuntimeError) -> Value {
    let mut value = diagnostic_value(error);
    value["typed_kind"] = value["kind"].clone();
    value["kind"] = json!(format!("{:?}", error.kind).to_lowercase());
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    fn message() -> RuntimeMessage {
        let mut ids = SequenceIdGenerator::new(920000);
        let run = ids.generate();
        let owner = blueprint::OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 3,
        };
        let instance = blueprint::InstanceHandle {
            owner,
            instance: ids.generate(),
            generation: 5,
        };
        let invocation = ids.generate();
        RuntimeMessage {
            scope: blueprint::InvocationScope {
                run,
                owner,
                instance,
                invocation,
                task: ids.generate(),
            },
            call: EffectCallId {
                invocation,
                frame: ids.generate(),
                node: "runtime-node".into(),
                ordinal: 17,
            },
            source: blueprint::SourceLocation {
                owner: blueprint::SourceOwner {
                    project: ids.next_raw(),
                    resource: ids.next_raw(),
                    definition: ids.generate(),
                },
                graph: ids.generate(),
                node: Some(ids.generate()),
                pin: Some(ids.generate()),
                port: Some(ids.generate()),
            },
            channel: RuntimeMessageChannel::Screen,
            text: "same text".into(),
            color: [1.; 4],
            duration: std::time::Duration::from_secs(2),
            key: Some("original-key".into()),
        }
    }
    #[test]
    fn messages_keep_scope_call_source_and_never_merge_equal_text_or_channels() {
        let mut original = message();
        let mut window = RunOutputWindow::new(original.scope.run);
        window.push(&original);
        window.push(&original);
        original.channel = RuntimeMessageChannel::Console;
        window.push(&original);
        let snapshot = window.snapshot();
        snapshot.validate().unwrap();
        assert_eq!(snapshot.records.len(), 3);
        assert_eq!(snapshot.next_sequence, 3);
        assert_eq!(snapshot.dropped, 0);
        assert_eq!(
            snapshot
                .records
                .iter()
                .map(|r| r.sequence)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        for record in &snapshot.records {
            assert_eq!(record.scope, DebugScope::from(original.scope));
            assert_eq!(record.call, RunOutputCall::from(&original.call));
            assert_eq!(
                serde_json::to_value(&record.source).unwrap(),
                serde_json::to_value(DebugSource::from(original.source.clone())).unwrap()
            );
            assert_eq!(record.text, "same text");
        }
        assert_eq!(snapshot.records[0].channel, RunOutputChannel::Screen);
        assert_eq!(snapshot.records[2].channel, RunOutputChannel::Console);
        assert_eq!(
            serde_json::to_value(&snapshot).unwrap(),
            serde_json::to_value(window.snapshot()).unwrap()
        );
        assert_eq!(original.key.as_deref(), Some("original-key"));
        assert_ne!(
            snapshot.epoch,
            RunOutputWindow::new(original.scope.run).snapshot().epoch
        );
    }
    #[test]
    fn eviction_and_oversized_complete_encoding_preserve_explicit_holes_and_counts() {
        let mut message = message();
        let mut window = RunOutputWindow::new(message.scope.run);
        for _ in 0..RUN_OUTPUT_MAX_RECORDS + 3 {
            window.push(&message);
        }
        let first = window.snapshot();
        first.validate().unwrap();
        assert!(first.records.len() <= RUN_OUTPUT_MAX_RECORDS);
        assert_eq!(first.first_sequence, first.dropped);
        assert_eq!(
            first.dropped,
            first.next_sequence - first.records.len() as u64
        );
        assert!(first.dropped >= 3);
        let old = first.next_sequence;
        message.text = "\0".repeat(RUN_OUTPUT_MAX_RECORD_BYTES / 2);
        window.push(&message);
        message.text = "after loss".into();
        window.push(&message);
        let after = window.snapshot();
        after.validate().unwrap();
        assert_eq!(after.next_sequence, old + 2);
        assert!(after.records.iter().all(|r| r.sequence != old));
        assert_eq!(after.records.last().unwrap().sequence, old + 1);
        assert!(after.dropped >= first.dropped + 1);
        assert_eq!(
            after.dropped,
            after.next_sequence - after.records.len() as u64
        );
        assert!(after.retained_bytes <= RUN_OUTPUT_MAX_BYTES);
        // The byte budget independently evicts long records before the count limit.
        let mut window = RunOutputWindow::new(message.scope.run);
        message.text = "x".repeat(50 * 1024);
        for _ in 0..8 {
            window.push(&message);
        }
        let after = window.snapshot();
        after.validate().unwrap();
        assert!(after.records.len() < 8);
        assert!(after.dropped > 0);
    }
    #[test]
    fn foreign_run_is_ignored_but_invalid_same_run_identity_is_an_allocated_loss() {
        let mut message = message();
        let mut window = RunOutputWindow::new(message.scope.run);
        let mut ids = SequenceIdGenerator::new(930000);
        message.scope.run = ids.generate();
        window.push(&message);
        assert_eq!(window.snapshot().next_sequence, 0);
        message.scope.run = window.run;
        message.call.invocation = ids.generate();
        window.push(&message);
        let snapshot = window.snapshot();
        snapshot.validate().unwrap();
        assert_eq!(snapshot.dropped, 1);
        assert_eq!(snapshot.first_sequence, 1);
        assert!(snapshot.records.is_empty());
    }
    #[test]
    fn counters_saturate_without_wrap_or_false_complete_claim() {
        let message = message();
        let mut window = RunOutputWindow::new(message.scope.run);
        window.next_sequence = u64::MAX - 1;
        window.dropped = u64::MAX - 1;
        window.push(&message);
        let first = window.snapshot();
        first.validate().unwrap();
        assert_eq!(first.records[0].sequence, u64::MAX - 1);
        assert!(first.saturated);
        assert_eq!(first.next_sequence, u64::MAX);
        window.push(&message);
        window.push(&message);
        let after = window.snapshot();
        after.validate().unwrap();
        assert_eq!(after.next_sequence, u64::MAX);
        assert_eq!(after.dropped, u64::MAX);
        assert_eq!(after.records.len(), 1);
        assert!(after.saturated);
    }
    #[test]
    fn codec_rejects_unknown_headers_fields_and_validate_rejects_malformed_identity_or_counters() {
        let message = message();
        let mut window = RunOutputWindow::new(message.scope.run);
        window.push(&message);
        let value = serde_json::to_value(window.snapshot()).unwrap();
        for (key, replacement) in [
            ("schema_id", json!("other")),
            ("schema_version", json!(2)),
            ("unexpected", json!(true)),
        ] {
            let mut invalid = value.clone();
            invalid[key] = replacement;
            assert!(serde_json::from_value::<RunOutputWindowSnapshot>(invalid).is_err());
        }
        for key in [
            "retained_bytes",
            "first_sequence",
            "next_sequence",
            "dropped",
        ] {
            let mut bad = window.snapshot();
            match key {
                "retained_bytes" => bad.retained_bytes += 1,
                "first_sequence" => bad.first_sequence += 1,
                "next_sequence" => bad.next_sequence = 0,
                "dropped" => bad.dropped += 1,
                _ => unreachable!(),
            };
            assert!(bad.validate().is_err(), "{key}");
        }
        let mut bad = window.snapshot();
        bad.records[0].scope.owner.generation += 1;
        assert!(bad.validate().is_err());
        let mut bad = window.snapshot();
        bad.epoch = "not-a-uuid".into();
        assert!(bad.validate().is_err());
        let mut bad = window.snapshot();
        bad.saturated = true;
        assert!(bad.validate().is_err());
        let mut wrong_call = window.snapshot();
        wrong_call.records[0].call.invocation = SequenceIdGenerator::new(935000).generate();
        assert!(wrong_call.validate().is_err());
        window.push(&message);
        let mut wrong_order = window.snapshot();
        wrong_order.records.swap(0, 1);
        wrong_order.first_sequence = wrong_order.records[0].sequence;
        assert!(wrong_order.validate().is_err());
        let mut bad = value.clone();
        bad["records"][0]["call"]["extra"] = json!(true);
        assert!(serde_json::from_value::<RunOutputWindowSnapshot>(bad).is_err());
        let mut bad = value;
        bad["records"][0]["channel"] = json!("unknown");
        assert!(serde_json::from_value::<RunOutputWindowSnapshot>(bad).is_err());
    }
    #[test]
    fn frozen_source_keeps_original_policy_and_counters_without_a_latest_lookup() {
        let mut ids = SequenceIdGenerator::new(940000);
        let mut input = crate::run_input::FrozenRunInput {
            project: ids.generate(),
            project_revision: cell_project::ProjectRevision::new(19),
            root: crate::run_input::FrozenAssetKey {
                asset: ids.generate(),
                pinned: None,
            },
            policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
            assets: Default::default(),
            fingerprint: db::BlobId::for_bytes(b"original"),
            floating: Default::default(),
            payload_bytes_limit: 1234,
            author_cursor: Some(cell_project::ProjectEditCursor {
                session: ids.generate(),
                seq: 23,
            }),
        };
        let original = frozen_source(&input);
        assert_eq!(original["policy"], "ConfirmedAuthor");
        assert_eq!(original["published_revision"], 19);
        assert_eq!(original["author_cursor"]["seq"], 23);
        input.policy = crate::run_input::RunReadPolicy::SavedPublished;
        assert_eq!(frozen_source(&input)["policy"], "SavedPublished");
        assert_eq!(
            frozen_source(&input)["fingerprint"],
            original["fingerprint"]
        );
    }
    #[test]
    fn diagnostic_projection_keeps_stable_codes_and_scope_without_private_text() {
        let message = message();
        let mut error = cell_runtime::RuntimeError::host_failure("PRIVATE outer message");
        let mut library = blueprint::LibraryCallError::new(
            blueprint::LibraryCallErrorKind::Business,
            "E_EXPECTED",
            "PRIVATE library message",
        );
        library.field = Some("PRIVATE field".into());
        library.source = Some(message.source.clone());
        error.scope = Some(Box::new(message.scope));
        error.source = Some(Box::new(message.source));
        error.library_error = Some(Box::new(library));
        let value = diagnostic_value(&error);
        assert_eq!(value["kind"], "host");
        assert_eq!(value["library_error"]["kind"], "business");
        assert_eq!(value["library_error"]["code"], "E_EXPECTED");
        assert!(!serde_json::to_string(&value).unwrap().contains("PRIVATE"));
        assert!(value.get("severity").is_none());
        assert_eq!(value["scope"]["run"], json!(message.scope.run));
    }

    #[test]
    fn gui_raw_diagnostic_kind_remains_compatible_with_a_separate_typed_kind() {
        use cell_runtime::RuntimeErrorKind;
        for kind in [
            RuntimeErrorKind::InvalidLimits,
            RuntimeErrorKind::InvalidHandle,
            RuntimeErrorKind::NotReady,
            RuntimeErrorKind::TypeMismatch,
            RuntimeErrorKind::UnknownEntry,
            RuntimeErrorKind::Host,
        ] {
            let mut error = cell_runtime::RuntimeError::host_failure("PRIVATE");
            error.kind = kind.clone();
            let gui = gui_diagnostic_value(&error);
            let typed = diagnostic_value(&error);
            assert_eq!(gui["kind"], format!("{kind:?}").to_lowercase());
            assert_eq!(gui["typed_kind"], typed["kind"]);
            assert_eq!(gui["scope"], typed["scope"]);
            assert!(!gui.to_string().contains("PRIVATE"));
        }
    }
}
