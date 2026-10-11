//! Project-scoped personal node breakpoint configuration, independent of UI and execution.
//!
//! Each enabled record applies to every matching code instance. The asset is the
//! code resource (including a shared Library), not its hosting UI/Scene endpoint.
//! This stores stable author identities only; exact source versions, node existence,
//! authorization, instance overrides and runtime installation belong to the caller.
//! Disabled records still consume the same identity and storage budgets.
//!
//! `save` and `restore` only encode/decode memory. No file, provider, Widget or
//! RunSession is accessed. Generation is a local optimistic-concurrency token,
//! deliberately excluded from JSON: reopening never imports an old token. The
//! caller must additionally retire asynchronous requests when replacing the model
//! or project session, even when reopening the same project.

use std::collections::BTreeMap;
use std::fmt;

pub(crate) mod binding;

use blueprint_editor::{BlueprintNodeId as AuthorNodeId, DefinitionId, GraphId};
use db::{AssetId, ProjectId};
use serde::{Deserialize, Serialize};

pub(crate) const USER_STATE_KEY: &str = "cell-baseline-1.blueprint-breakpoints.v1";
pub(crate) const MAX_PROJECT_BREAKPOINTS: usize = 4096;
pub(crate) const MAX_DEFINITION_BREAKPOINTS: usize = 1024;
/// Applies to input bytes and the complete canonical JSON configuration.
pub(crate) const MAX_CONFIG_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_PAGE_RECORDS: usize = 256;
pub(crate) const MAX_PAGE_BYTES: usize = 128 * 1024;
const FORMAT_GENERATION: &str = "cell-baseline-1";
const SCHEMA_ID: &str = "cell.blueprint_breakpoints";
const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BreakpointTarget {
    pub project: ProjectId,
    pub asset: AssetId,
    pub definition: DefinitionId,
    pub graph: GraphId,
    pub node: AuthorNodeId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BreakpointRecord {
    pub target: BreakpointTarget,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum BreakpointError {
    ProjectMismatch {
        expected: ProjectId,
        actual: ProjectId,
    },
    StaleGeneration {
        expected: u64,
        actual: u64,
    },
    GenerationExhausted,
    DuplicateTarget(BreakpointTarget),
    ProjectLimit,
    DefinitionLimit {
        asset: AssetId,
        definition: DefinitionId,
    },
    ByteLimit {
        limit: usize,
        actual: usize,
    },
    InvalidJson(String),
    UnsupportedFormat,
    InvalidPage,
}

impl fmt::Display for BreakpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProjectMismatch { expected, actual } => {
                write!(
                    f,
                    "breakpoint project mismatch: expected {expected}, got {actual}"
                )
            }
            Self::StaleGeneration { expected, actual } => {
                write!(
                    f,
                    "stale breakpoint generation: expected {expected}, current {actual}"
                )
            }
            Self::GenerationExhausted => f.write_str("breakpoint generation exhausted"),
            Self::DuplicateTarget(target) => write!(f, "duplicate breakpoint target: {target:?}"),
            Self::ProjectLimit => f.write_str("project breakpoint limit exceeded"),
            Self::DefinitionLimit { asset, definition } => {
                write!(f, "breakpoint limit exceeded for code {asset}/{definition}")
            }
            Self::ByteLimit { limit, actual } => {
                write!(f, "breakpoint byte limit exceeded: {actual} > {limit}")
            }
            Self::InvalidJson(message) => write!(f, "invalid breakpoint JSON: {message}"),
            Self::UnsupportedFormat => f.write_str("unsupported breakpoint format or version"),
            Self::InvalidPage => f.write_str("invalid breakpoint page offset or limit"),
        }
    }
}

impl std::error::Error for BreakpointError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BreakpointChange {
    pub generation: u64,
    pub changed: bool,
}

/// A byte snapshot to hand to the existing project user-state writer. This is
/// not a persistence acknowledgement; the caller tracks its write completion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SavedBreakpointConfiguration {
    pub project: ProjectId,
    pub generation: u64,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct BreakpointPage {
    pub project: ProjectId,
    pub generation: u64,
    pub total: usize,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub records: Vec<BreakpointRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredConfiguration {
    format_generation: String,
    schema_id: String,
    schema_version: u32,
    project: ProjectId,
    records: Vec<BreakpointRecord>,
}

type Records = BTreeMap<BreakpointTarget, bool>;

/// One project's desired configuration. No mutable access to records is exposed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BreakpointConfiguration {
    project: ProjectId,
    generation: u64,
    records: Records,
}

impl BreakpointConfiguration {
    /// Typed Cell IDs reject nil/malformed IDs before this constructor is called.
    pub(crate) fn new(project: ProjectId) -> Self {
        Self {
            project,
            generation: 0,
            records: BTreeMap::new(),
        }
    }

    pub(crate) fn project(&self) -> ProjectId {
        self.project
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    /// Explicit set is idempotent; false retains a disabled record, not a removal.
    pub(crate) fn set(
        &mut self,
        expected_generation: u64,
        record: BreakpointRecord,
    ) -> Result<BreakpointChange, BreakpointError> {
        self.guard(record.target.project, expected_generation)?;
        if self.records.get(&record.target) == Some(&record.enabled) {
            return Ok(self.unchanged());
        }
        let mut candidate = self.records.clone();
        candidate.insert(record.target, record.enabled);
        self.commit(validate_records(self.project, records_iter(&candidate))?)
    }

    pub(crate) fn remove(
        &mut self,
        expected_generation: u64,
        target: BreakpointTarget,
    ) -> Result<BreakpointChange, BreakpointError> {
        self.guard(target.project, expected_generation)?;
        if !self.records.contains_key(&target) {
            return Ok(self.unchanged());
        }
        let mut candidate = self.records.clone();
        candidate.remove(&target);
        self.commit(candidate)
    }

    pub(crate) fn clear(
        &mut self,
        project: ProjectId,
        expected_generation: u64,
    ) -> Result<BreakpointChange, BreakpointError> {
        self.guard(project, expected_generation)?;
        self.commit(BTreeMap::new())
    }

    /// Atomic batch replacement. Duplicate identities are errors even when their
    /// enabled values agree. Input iteration stops at the first invalid record.
    pub(crate) fn replace(
        &mut self,
        project: ProjectId,
        expected_generation: u64,
        records: impl IntoIterator<Item = BreakpointRecord>,
    ) -> Result<BreakpointChange, BreakpointError> {
        self.guard(project, expected_generation)?;
        let candidate = validate_records(self.project, records)?;
        self.commit(candidate)
    }

    /// Read-only deterministic ordering by the complete stable author identity.
    /// Pass the same generation across pages; mutations reject subsequent stale
    /// pages instead of silently skipping or repeating records.
    pub(crate) fn page(
        &self,
        project: ProjectId,
        expected_generation: u64,
        offset: usize,
        limit: usize,
    ) -> Result<BreakpointPage, BreakpointError> {
        self.guard(project, expected_generation)?;
        if limit == 0 || limit > MAX_PAGE_RECORDS || offset > self.records.len() {
            return Err(BreakpointError::InvalidPage);
        }
        let records: Vec<_> = records_iter(&self.records)
            .skip(offset)
            .take(limit)
            .collect();
        let end = offset + records.len();
        let page = BreakpointPage {
            project: self.project,
            generation: self.generation,
            total: self.records.len(),
            offset,
            next_offset: (end < self.records.len()).then_some(end),
            records,
        };
        check_bytes(json_bytes(&page)?.len(), MAX_PAGE_BYTES)?;
        Ok(page)
    }

    /// Encode a project-specific snapshot without performing I/O or changing state.
    pub(crate) fn save(
        &self,
        project: ProjectId,
    ) -> Result<SavedBreakpointConfiguration, BreakpointError> {
        check_project(self.project, project)?;
        Ok(SavedBreakpointConfiguration {
            project,
            generation: self.generation,
            bytes: encode_records(project, &self.records)?,
        })
    }

    /// Apply loaded bytes only if no accepted change occurred since the load
    /// began. Invalid input never clears or partially replaces existing records.
    /// Restoring identical content is a no-op; changed content advances the local
    /// generation once, independently of the previous process's generation.
    pub(crate) fn restore(
        &mut self,
        project: ProjectId,
        expected_generation: u64,
        bytes: &[u8],
    ) -> Result<BreakpointChange, BreakpointError> {
        self.guard(project, expected_generation)?;
        check_bytes(bytes.len(), MAX_CONFIG_BYTES)?;
        let stored: StoredConfiguration = serde_json::from_slice(bytes)
            .map_err(|error| BreakpointError::InvalidJson(error.to_string()))?;
        if stored.format_generation != FORMAT_GENERATION
            || stored.schema_id != SCHEMA_ID
            || stored.schema_version != SCHEMA_VERSION
        {
            return Err(BreakpointError::UnsupportedFormat);
        }
        check_project(self.project, stored.project)?;
        let candidate = validate_records(self.project, stored.records)?;
        self.commit(candidate)
    }

    fn guard(&self, project: ProjectId, expected: u64) -> Result<(), BreakpointError> {
        check_project(self.project, project)?;
        if self.generation != expected {
            return Err(BreakpointError::StaleGeneration {
                expected,
                actual: self.generation,
            });
        }
        Ok(())
    }

    fn unchanged(&self) -> BreakpointChange {
        BreakpointChange {
            generation: self.generation,
            changed: false,
        }
    }

    /// All validation and encoding occur before the two infallible assignments.
    fn commit(&mut self, candidate: Records) -> Result<BreakpointChange, BreakpointError> {
        if self.records == candidate {
            return Ok(self.unchanged());
        }
        encode_records(self.project, &candidate)?;
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(BreakpointError::GenerationExhausted)?;
        self.records = candidate;
        self.generation = generation;
        Ok(BreakpointChange {
            generation,
            changed: true,
        })
    }
}

fn check_project(expected: ProjectId, actual: ProjectId) -> Result<(), BreakpointError> {
    if expected != actual {
        return Err(BreakpointError::ProjectMismatch { expected, actual });
    }
    Ok(())
}

fn check_bytes(actual: usize, limit: usize) -> Result<(), BreakpointError> {
    if actual > limit {
        return Err(BreakpointError::ByteLimit { limit, actual });
    }
    Ok(())
}

fn records_iter(records: &Records) -> impl Iterator<Item = BreakpointRecord> + '_ {
    records
        .iter()
        .map(|(&target, &enabled)| BreakpointRecord { target, enabled })
}

fn validate_records(
    project: ProjectId,
    records: impl IntoIterator<Item = BreakpointRecord>,
) -> Result<Records, BreakpointError> {
    let mut candidate = Records::new();
    let mut counts = BTreeMap::<(AssetId, DefinitionId), usize>::new();
    for record in records {
        check_project(project, record.target.project)?;
        if candidate.contains_key(&record.target) {
            return Err(BreakpointError::DuplicateTarget(record.target));
        }
        if candidate.len() == MAX_PROJECT_BREAKPOINTS {
            return Err(BreakpointError::ProjectLimit);
        }
        let key = (record.target.asset, record.target.definition);
        let count = counts.entry(key).or_default();
        if *count == MAX_DEFINITION_BREAKPOINTS {
            return Err(BreakpointError::DefinitionLimit {
                asset: key.0,
                definition: key.1,
            });
        }
        *count += 1;
        candidate.insert(record.target, record.enabled);
    }
    Ok(candidate)
}

fn json_bytes(value: &impl Serialize) -> Result<Vec<u8>, BreakpointError> {
    serde_json::to_vec(value).map_err(|error| BreakpointError::InvalidJson(error.to_string()))
}

fn encode_records(project: ProjectId, records: &Records) -> Result<Vec<u8>, BreakpointError> {
    let bytes = json_bytes(&StoredConfiguration {
        format_generation: FORMAT_GENERATION.into(),
        schema_id: SCHEMA_ID.into(),
        schema_version: SCHEMA_VERSION,
        project,
        records: records_iter(records).collect(),
    })?;
    check_bytes(bytes.len(), MAX_CONFIG_BYTES)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use serde_json::{Value, json};

    fn fixture() -> (BreakpointConfiguration, BreakpointRecord, ProjectId) {
        let mut ids = SequenceIdGenerator::new(1);
        let project = ids.generate();
        let record = BreakpointRecord {
            target: BreakpointTarget {
                project,
                asset: ids.generate(),
                definition: ids.generate(),
                graph: ids.generate(),
                node: ids.generate(),
            },
            enabled: true,
        };
        (
            BreakpointConfiguration::new(project),
            record,
            ids.generate(),
        )
    }

    fn batch(record: BreakpointRecord, count: usize) -> Vec<BreakpointRecord> {
        let mut ids = SequenceIdGenerator::new(100);
        (0..count)
            .map(|index| {
                let mut record = record;
                // Several definitions stay individually within their budgets.
                record.target.definition = DefinitionId::from_bytes(
                    (10_000u128 + (index / MAX_DEFINITION_BREAKPOINTS) as u128).to_be_bytes(),
                )
                .unwrap();
                record.target.node = ids.generate();
                record
            })
            .collect()
    }

    fn stored_value(model: &BreakpointConfiguration) -> Value {
        serde_json::from_slice(&model.save(model.project()).unwrap().bytes).unwrap()
    }

    fn restore_value(
        model: &mut BreakpointConfiguration,
        value: &Value,
    ) -> Result<BreakpointChange, BreakpointError> {
        model.restore(
            model.project(),
            model.generation(),
            &serde_json::to_vec(value).unwrap(),
        )
    }

    #[test]
    fn set_remove_clear_are_idempotent_and_disabled_is_retained() {
        let (mut model, mut record, _) = fixture();
        let project = model.project();
        assert_eq!(
            model.clear(project, 0).unwrap(),
            BreakpointChange {
                generation: 0,
                changed: false
            }
        );
        assert_eq!(
            model.set(0, record).unwrap(),
            BreakpointChange {
                generation: 1,
                changed: true
            }
        );
        assert!(!model.set(1, record).unwrap().changed);
        record.enabled = false;
        assert_eq!(model.set(1, record).unwrap().generation, 2);
        assert_eq!(model.len(), 1);
        assert_eq!(model.page(project, 2, 0, 1).unwrap().records, vec![record]);
        assert!(!model.set(2, record).unwrap().changed);
        assert_eq!(model.remove(2, record.target).unwrap().generation, 3);
        assert!(!model.remove(3, record.target).unwrap().changed);
        assert!(!model.clear(project, 3).unwrap().changed);
        model.set(3, record).unwrap();
        assert_eq!(model.clear(project, 4).unwrap().generation, 5);
        assert!(!model.clear(project, 5).unwrap().changed);
    }

    #[test]
    fn full_identity_distinguishes_assets_definitions_graphs_and_nodes() {
        let (mut model, record, _) = fixture();
        let mut ids = SequenceIdGenerator::new(100);
        let mut records = vec![record; 5];
        records[1].target.asset = ids.generate();
        records[2].target.definition = ids.generate();
        records[3].target.graph = ids.generate();
        records[4].target.node = ids.generate();
        model.replace(model.project(), 0, records.clone()).unwrap();
        assert_eq!(model.len(), 5);
        records.reverse();
        assert!(!model.replace(model.project(), 1, records).unwrap().changed);
    }

    #[test]
    fn cross_project_operations_and_duplicate_batches_are_atomic() {
        let (mut model, record, other_project) = fixture();
        model.set(0, record).unwrap();
        let before = model.clone();
        let mut foreign = record;
        foreign.target.project = other_project;
        assert!(matches!(
            model.set(1, foreign),
            Err(BreakpointError::ProjectMismatch { .. })
        ));
        assert!(model.remove(1, foreign.target).is_err());
        assert!(model.clear(other_project, 1).is_err());
        assert!(model.replace(other_project, 1, []).is_err());
        assert!(
            model
                .replace(model.project(), 1, [record, foreign])
                .is_err()
        );
        assert!(model.save(other_project).is_err());
        assert!(model.page(other_project, 1, 0, 1).is_err());
        for enabled in [false, true] {
            let duplicate = BreakpointRecord { enabled, ..record };
            assert_eq!(
                model.replace(model.project(), 1, [record, duplicate]),
                Err(BreakpointError::DuplicateTarget(record.target))
            );
        }
        assert_eq!(model, before);
    }

    #[test]
    fn definition_limit_counts_disabled_records_across_graphs() {
        let (mut model, record, _) = fixture();
        let mut records = batch(record, MAX_DEFINITION_BREAKPOINTS);
        for record in &mut records {
            record.enabled = false;
        }
        model.replace(model.project(), 0, records.clone()).unwrap();
        let before = model.clone();
        let mut extra = records[0];
        extra.target.graph = GraphId::from_bytes(999_999u128.to_be_bytes()).unwrap();
        assert!(matches!(
            model.set(1, extra),
            Err(BreakpointError::DefinitionLimit { .. })
        ));
        records.push(extra);
        assert!(matches!(
            model.replace(model.project(), 1, records),
            Err(BreakpointError::DefinitionLimit { .. })
        ));
        assert_eq!(model, before);
    }

    #[test]
    fn project_and_encoded_byte_limits_reject_entire_candidate() {
        let (mut model, record, _) = fixture();
        model.set(0, record).unwrap();
        let before = model.clone();
        assert_eq!(
            model.replace(
                model.project(),
                1,
                batch(record, MAX_PROJECT_BREAKPOINTS + 1)
            ),
            Err(BreakpointError::ProjectLimit)
        );
        // Repeated full typed identities make the byte budget stricter than the
        // count ceiling. Both are upper bounds, not a promise that 4096 fit.
        assert!(matches!(
            model.replace(model.project(), 1, batch(record, MAX_PROJECT_BREAKPOINTS)),
            Err(BreakpointError::ByteLimit {
                limit: MAX_CONFIG_BYTES,
                ..
            })
        ));
        let oversized = vec![b' '; MAX_CONFIG_BYTES + 1];
        assert_eq!(
            model.restore(model.project(), 1, &oversized),
            Err(BreakpointError::ByteLimit {
                limit: MAX_CONFIG_BYTES,
                actual: oversized.len()
            })
        );
        assert_eq!(model, before);
    }

    #[test]
    fn codec_roundtrip_preserves_enabled_state_and_canonical_order() {
        let (mut model, record, _) = fixture();
        let mut records = batch(record, 3);
        records[1].enabled = false;
        model.replace(model.project(), 0, records.clone()).unwrap();
        model.clear(model.project(), 1).unwrap();
        model.replace(model.project(), 2, records).unwrap();
        let saved = model.save(model.project()).unwrap();
        assert_eq!(saved.generation, 3);
        let mut reopened = BreakpointConfiguration::new(saved.project);
        assert_eq!(
            reopened
                .restore(saved.project, 0, &saved.bytes)
                .unwrap()
                .generation,
            1
        );
        assert_eq!(reopened.save(saved.project).unwrap().bytes, saved.bytes);
        assert!(
            !reopened
                .restore(saved.project, 1, &saved.bytes)
                .unwrap()
                .changed
        );
        assert_eq!(
            reopened.page(saved.project, 1, 0, 3).unwrap().records,
            model.page(saved.project, 3, 0, 3).unwrap().records
        );
        let value = stored_value(&reopened);
        assert!(value.get("generation").is_none());
        assert!(value.get("run").is_none());
        assert!(value.get("instance").is_none());
    }

    #[test]
    fn malformed_versions_projects_duplicates_and_ids_never_replace_old_state() {
        let (mut model, record, other_project) = fixture();
        model.set(0, record).unwrap();
        let before = model.clone();
        let good = stored_value(&model);
        for (key, value) in [
            ("format_generation", json!("old")),
            ("schema_id", json!("other")),
            ("schema_version", json!(2)),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert_eq!(
                restore_value(&mut model, &bad),
                Err(BreakpointError::UnsupportedFormat)
            );
        }
        let mut foreign = good.clone();
        foreign["project"] = json!(other_project);
        assert!(matches!(
            restore_value(&mut model, &foreign),
            Err(BreakpointError::ProjectMismatch { .. })
        ));
        foreign = good.clone();
        foreign["records"][0]["target"]["project"] = json!(other_project);
        assert!(matches!(
            restore_value(&mut model, &foreign),
            Err(BreakpointError::ProjectMismatch { .. })
        ));
        let mut duplicate = good.clone();
        duplicate["records"]
            .as_array_mut()
            .unwrap()
            .push(good["records"][0].clone());
        assert_eq!(
            restore_value(&mut model, &duplicate),
            Err(BreakpointError::DuplicateTarget(record.target))
        );
        let mut unknown = good.clone();
        unknown["instance"] = json!("not-persistent");
        assert!(matches!(
            restore_value(&mut model, &unknown),
            Err(BreakpointError::InvalidJson(_))
        ));
        for invalid in ["project:00000000-0000-0000-0000-000000000000", "not-an-id"] {
            let mut bad = good.clone();
            bad["project"] = json!(invalid);
            assert!(matches!(
                restore_value(&mut model, &bad),
                Err(BreakpointError::InvalidJson(_))
            ));
        }
        for bytes in [b"{".as_slice(), b"null".as_slice(), b"{}".as_slice()] {
            assert!(matches!(
                model.restore(model.project(), 1, bytes),
                Err(BreakpointError::InvalidJson(_))
            ));
        }
        assert_eq!(model, before);
    }

    #[test]
    fn decode_enforces_definition_and_project_limits_atomically() {
        let (mut model, record, _) = fixture();
        model.set(0, record).unwrap();
        let before = model.clone();
        let mut bad = stored_value(&model);
        let mut records = batch(record, MAX_DEFINITION_BREAKPOINTS + 1);
        let definition = records[0].target.definition;
        for record in &mut records {
            record.target.definition = definition;
        }
        bad["records"] = json!(records);
        assert!(matches!(
            restore_value(&mut model, &bad),
            Err(BreakpointError::DefinitionLimit { .. })
        ));
        // More than 4096 full identity records already exceed the JSON byte
        // budget, so decode is allowed to reject bytes before counting records.
        bad["records"] = json!(batch(record, MAX_PROJECT_BREAKPOINTS + 1));
        assert!(matches!(
            restore_value(&mut model, &bad),
            Err(BreakpointError::ByteLimit { .. } | BreakpointError::ProjectLimit)
        ));
        assert_eq!(model, before);
    }

    #[test]
    fn late_restore_and_stale_mutations_cannot_undo_a_local_edit() {
        let (mut model, mut record, other_project) = fixture();
        model.set(0, record).unwrap();
        let saved = model.save(model.project()).unwrap();
        let expected = model.generation();
        record.enabled = false;
        model.set(expected, record).unwrap();
        let before = model.clone();
        let stale = BreakpointError::StaleGeneration {
            expected: 1,
            actual: 2,
        };
        assert_eq!(
            model.restore(model.project(), expected, &saved.bytes),
            Err(stale.clone())
        );
        assert_eq!(model.set(expected, record), Err(stale.clone()));
        assert_eq!(model.remove(expected, record.target), Err(stale.clone()));
        assert_eq!(model.clear(model.project(), expected), Err(stale.clone()));
        assert_eq!(model.replace(model.project(), expected, []), Err(stale));
        assert!(model.restore(other_project, 2, &saved.bytes).is_err());
        assert_eq!(model, before);
    }

    #[test]
    fn pagination_is_bounded_readonly_and_rejects_mixed_generations() {
        let (mut model, record, _) = fixture();
        model
            .replace(model.project(), 0, batch(record, 300))
            .unwrap();
        let before = model.clone();
        let first = model.page(model.project(), 1, 0, MAX_PAGE_RECORDS).unwrap();
        assert_eq!(first.records.len(), 256);
        assert_eq!(first.next_offset, Some(256));
        let last = model
            .page(model.project(), 1, first.next_offset.unwrap(), 256)
            .unwrap();
        assert_eq!(last.records.len(), 44);
        assert_eq!(last.next_offset, None);
        assert!(first.records.last().unwrap().target < last.records[0].target);
        assert!(
            model
                .page(model.project(), 1, 300, 1)
                .unwrap()
                .records
                .is_empty()
        );
        for (offset, limit) in [(0, 0), (0, 257), (301, 1), (usize::MAX, 1)] {
            assert_eq!(
                model.page(model.project(), 1, offset, limit),
                Err(BreakpointError::InvalidPage)
            );
        }
        assert_eq!(model, before);
        model.clear(model.project(), 1).unwrap();
        assert!(matches!(
            model.page(model.project(), 1, 256, 256),
            Err(BreakpointError::StaleGeneration { .. })
        ));
    }

    #[test]
    fn generation_overflow_rejects_changes_but_allows_noops() {
        let (mut model, record, _) = fixture();
        model.generation = u64::MAX;
        let before = model.clone();
        assert_eq!(
            model.set(u64::MAX, record),
            Err(BreakpointError::GenerationExhausted)
        );
        assert_eq!(model, before);
        assert!(!model.clear(model.project(), u64::MAX).unwrap().changed);
    }
}
