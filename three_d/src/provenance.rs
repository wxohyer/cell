//! Source identity, mapping and import evidence. These records do not implement an importer.
//!
//! Deserialization is structural; callers must validate with their trusted limits before use.
//! Byte limits here bound declared metadata and statistics, not a decoder's live allocations.

use std::collections::BTreeSet;

use db::{AssetId, AssetRevisionId, BlobId};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const SOURCE_MAP_SCHEMA_ID: &str = "cell.source_map";
pub const IMPORT_REPORT_SCHEMA_ID: &str = "cell.import_report";
pub const PROVENANCE_SCHEMA_VERSION: u32 = 1;
pub const MAX_PROVENANCE_BYTES: usize = 1024 * 1024;

/// Only persistent native IDs or explicitly maintained sidecar IDs are representable.
/// An array offset, display name or hierarchy position must never be promoted into either.
/// A pure validator cannot establish that an external producer honors this promise.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceObjectIdentity {
    Persistent { id: String },
    Sidecar { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceIdentity {
    pub project_namespace: String,
    pub object: SourceObjectIdentity,
}

impl SourceIdentity {
    pub fn validate(&self) -> Result<(), ProvenanceError> {
        Meter::new(&ProvenanceLimits::default()).source(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceTarget {
    pub asset: AssetId,
    /// Stable author identity within the asset, never a packed array index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_id: Option<String>,
    /// The imported baseline is a content version, not part of target identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_revision: Option<AssetRevisionId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceMapping {
    pub source: SourceIdentity,
    pub target: SourceTarget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceMap {
    pub format_generation: String,
    pub schema_id: String,
    pub schema_version: u32,
    pub mappings: Vec<SourceMapping>,
}

impl Default for SourceMap {
    fn default() -> Self {
        Self::new()
    }
}

impl SourceMap {
    pub fn new() -> Self {
        Self {
            format_generation: crate::FORMAT_GENERATION.into(),
            schema_id: SOURCE_MAP_SCHEMA_ID.into(),
            schema_version: PROVENANCE_SCHEMA_VERSION,
            mappings: Vec::new(),
        }
    }

    /// Checks the byte ceiling before parsing untrusted records.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProvenanceError> {
        bounded(
            "descriptor_bytes",
            bytes.len() as u64,
            MAX_PROVENANCE_BYTES as u64,
        )?;
        let record: Self =
            serde_json::from_slice(bytes).map_err(|e| ProvenanceError::Json(e.to_string()))?;
        record.validate()?;
        Ok(record)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProvenanceError> {
        self.validate()?;
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| ProvenanceError::Json(e.to_string()))?;
        bounded(
            "descriptor_bytes",
            bytes.len() as u64,
            MAX_PROVENANCE_BYTES as u64,
        )?;
        Ok(bytes)
    }

    pub fn validate(&self) -> Result<(), ProvenanceError> {
        self.validate_with_limits(&ProvenanceLimits::default())
    }

    pub fn validate_with_limits(&self, limits: &ProvenanceLimits) -> Result<(), ProvenanceError> {
        let mut meter = Meter::new(limits);
        if self.format_generation != crate::FORMAT_GENERATION {
            return Err(ProvenanceError::UnsupportedGeneration);
        }
        meter.schema(&self.schema_id, self.schema_version, SOURCE_MAP_SCHEMA_ID)?;
        count("mappings", self.mappings.len(), limits.max_mappings)?;
        let mut sources = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for (index, mapping) in self.mappings.iter().enumerate() {
            meter.source(&mapping.source)?;
            meter.target(&mapping.target)?;
            if !sources.insert(&mapping.source) {
                return Err(ProvenanceError::DuplicateSource { index });
            }
            if !targets.insert((mapping.target.asset, mapping.target.local_id.as_deref())) {
                return Err(ProvenanceError::DuplicateTarget { index });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImporterIdentity {
    pub name: String,
    pub version: String,
    /// Exactness is scoped to this declared semantic profile, not pixel equivalence.
    pub profile: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDependencyDigest {
    pub source: SourceIdentity,
    /// Reuses the project's SHA-256 BlobId contract; no alternate digest encoding.
    pub digest: BlobId,
    pub byte_length: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportFidelity {
    Exact,
    Baked,
    Approximate,
    PreservedOnly,
    Unsupported,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportLoss {
    pub feature: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportOutcome {
    pub source: SourceIdentity,
    pub target: Option<SourceTarget>,
    pub fidelity: ImportFidelity,
    /// Non-exact outcomes must describe the baked, changed, unavailable or failed semantics.
    pub losses: Vec<ImportLoss>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_action: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportWarning {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceIdentity>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportStatistics {
    pub input_bytes: u64,
    pub decoded_bytes: u64,
    pub output_bytes: u64,
    pub input_objects: u64,
    pub output_assets: u64,
    pub output_blobs: u64,
}

/// The budget declared for this conversion. Validation also applies the caller's ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportBudget {
    pub max_input_bytes: u64,
    pub max_decoded_bytes: u64,
    pub max_output_bytes: u64,
    pub max_input_objects: u64,
    pub max_output_assets: u64,
    pub max_output_blobs: u64,
}

impl Default for ImportBudget {
    fn default() -> Self {
        Self {
            max_input_bytes: 16 * 1024 * 1024 * 1024,
            max_decoded_bytes: 64 * 1024 * 1024 * 1024,
            max_output_bytes: 16 * 1024 * 1024 * 1024,
            max_input_objects: 1_000_000,
            max_output_assets: 2048,
            max_output_blobs: 4096,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportReport {
    pub format_generation: String,
    pub schema_id: String,
    pub schema_version: u32,
    pub importer: ImporterIdentity,
    pub dependencies: Vec<SourceDependencyDigest>,
    pub outcomes: Vec<ImportOutcome>,
    pub warnings: Vec<ImportWarning>,
    pub budget: ImportBudget,
    pub statistics: ImportStatistics,
}

impl ImportReport {
    pub fn new(importer: ImporterIdentity) -> Self {
        Self {
            format_generation: crate::FORMAT_GENERATION.into(),
            schema_id: IMPORT_REPORT_SCHEMA_ID.into(),
            schema_version: PROVENANCE_SCHEMA_VERSION,
            importer,
            dependencies: Vec::new(),
            outcomes: Vec::new(),
            warnings: Vec::new(),
            budget: ImportBudget::default(),
            statistics: ImportStatistics::default(),
        }
    }

    /// Checks the byte ceiling before parsing untrusted records.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProvenanceError> {
        bounded(
            "descriptor_bytes",
            bytes.len() as u64,
            MAX_PROVENANCE_BYTES as u64,
        )?;
        let record: Self =
            serde_json::from_slice(bytes).map_err(|e| ProvenanceError::Json(e.to_string()))?;
        record.validate()?;
        Ok(record)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProvenanceError> {
        self.validate()?;
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| ProvenanceError::Json(e.to_string()))?;
        bounded(
            "descriptor_bytes",
            bytes.len() as u64,
            MAX_PROVENANCE_BYTES as u64,
        )?;
        Ok(bytes)
    }

    pub fn validate(&self) -> Result<(), ProvenanceError> {
        self.validate_with_limits(&ProvenanceLimits::default())
    }

    pub fn validate_with_limits(&self, limits: &ProvenanceLimits) -> Result<(), ProvenanceError> {
        let mut meter = Meter::new(limits);
        if self.format_generation != crate::FORMAT_GENERATION {
            return Err(ProvenanceError::UnsupportedGeneration);
        }
        meter.schema(
            &self.schema_id,
            self.schema_version,
            IMPORT_REPORT_SCHEMA_ID,
        )?;
        count(
            "dependencies",
            self.dependencies.len(),
            limits.max_dependencies,
        )?;
        count("outcomes", self.outcomes.len(), limits.max_outcomes)?;
        count("warnings", self.warnings.len(), limits.max_warnings)?;
        meter.identifier("importer.name", &self.importer.name)?;
        meter.identifier("importer.version", &self.importer.version)?;
        meter.identifier("importer.profile", &self.importer.profile)?;
        self.validate_statistics_budget(limits)?;

        let mut dependencies = BTreeSet::new();
        let mut dependency_bytes = 0u64;
        for (index, dependency) in self.dependencies.iter().enumerate() {
            meter.source(&dependency.source)?;
            if !dependencies.insert(&dependency.source) {
                return Err(ProvenanceError::DuplicateDependency { index });
            }
            dependency_bytes = dependency_bytes.checked_add(dependency.byte_length).ok_or(
                ProvenanceError::ArithmeticOverflow {
                    field: "dependency_bytes",
                },
            )?;
        }
        if dependency_bytes > self.statistics.input_bytes {
            return Err(ProvenanceError::InconsistentStatistics {
                field: "input_bytes",
            });
        }
        if self.statistics.input_objects < self.outcomes.len() as u64 {
            return Err(ProvenanceError::InconsistentStatistics {
                field: "input_objects",
            });
        }

        let mut sources = BTreeSet::new();
        let mut targets = BTreeSet::new();
        let mut assets = BTreeSet::new();
        let mut losses = 0usize;
        for (index, outcome) in self.outcomes.iter().enumerate() {
            meter.source(&outcome.source)?;
            if !sources.insert(&outcome.source) {
                return Err(ProvenanceError::DuplicateSource { index });
            }
            if let Some(target) = &outcome.target {
                meter.target(target)?;
                if !targets.insert((target.asset, target.local_id.as_deref())) {
                    return Err(ProvenanceError::DuplicateTarget { index });
                }
                assets.insert(target.asset);
            }
            // PreservedOnly can retain source bytes in an ImportRecord without producing
            // a converted target. Its enclosing record validates that source retention.
            let target_valid = match outcome.fidelity {
                ImportFidelity::Exact | ImportFidelity::Baked | ImportFidelity::Approximate => {
                    outcome.target.is_some()
                }
                ImportFidelity::Unsupported | ImportFidelity::Failed => outcome.target.is_none(),
                ImportFidelity::PreservedOnly => true,
            };
            if !target_valid {
                return Err(ProvenanceError::InvalidOutcome {
                    index,
                    reason: "fidelity and output target disagree",
                });
            }
            if (outcome.fidelity == ImportFidelity::Exact) != outcome.losses.is_empty() {
                return Err(ProvenanceError::InvalidOutcome {
                    index,
                    reason: "non-exact results need explicit losses; exact results cannot claim losses",
                });
            }
            losses = losses
                .checked_add(outcome.losses.len())
                .ok_or(ProvenanceError::ArithmeticOverflow { field: "losses" })?;
            count("losses", losses, limits.max_losses)?;
            for loss in &outcome.losses {
                meter.identifier("loss.feature", &loss.feature)?;
                meter.prose("loss.description", &loss.description)?;
            }
            if let Some(action) = &outcome.required_action {
                meter.prose("required_action", action)?;
            }
        }
        if self.statistics.output_assets != assets.len() as u64 {
            return Err(ProvenanceError::InconsistentStatistics {
                field: "output_assets",
            });
        }
        for warning in &self.warnings {
            meter.identifier("warning.code", &warning.code)?;
            meter.prose("warning.message", &warning.message)?;
            if let Some(source) = &warning.source {
                meter.source(source)?;
            }
        }
        Ok(())
    }

    fn validate_statistics_budget(&self, limits: &ProvenanceLimits) -> Result<(), ProvenanceError> {
        let declared = self.budget.values();
        let trusted = limits.max_import.values();
        let actual = [
            self.statistics.input_bytes,
            self.statistics.decoded_bytes,
            self.statistics.output_bytes,
            self.statistics.input_objects,
            self.statistics.output_assets,
            self.statistics.output_blobs,
        ];
        for (index, (field, declared)) in declared.into_iter().enumerate() {
            bounded(field, declared, trusted[index].1)?;
            bounded(field, actual[index], declared)?;
        }
        Ok(())
    }
}

impl ImportBudget {
    fn values(self) -> [(&'static str, u64); 6] {
        [
            ("input_bytes", self.max_input_bytes),
            ("decoded_bytes", self.max_decoded_bytes),
            ("output_bytes", self.max_output_bytes),
            ("input_objects", self.max_input_objects),
            ("output_assets", self.max_output_assets),
            ("output_blobs", self.max_output_blobs),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvenanceLimits {
    pub max_mappings: usize,
    pub max_dependencies: usize,
    pub max_outcomes: usize,
    pub max_warnings: usize,
    pub max_losses: usize,
    pub max_identifier_bytes: usize,
    pub max_local_id_bytes: usize,
    pub max_text_field_bytes: usize,
    pub max_total_text_bytes: u64,
    pub max_import: ImportBudget,
}

impl Default for ProvenanceLimits {
    fn default() -> Self {
        Self {
            max_mappings: 16_384,
            max_dependencies: 4096,
            max_outcomes: 16_384,
            max_warnings: 4096,
            max_losses: 16_384,
            max_identifier_bytes: 1024,
            max_local_id_bytes: 128,
            max_text_field_bytes: 4096,
            max_total_text_bytes: 4 * 1024 * 1024,
            max_import: ImportBudget::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ProvenanceError {
    #[error("unsupported provenance format generation")]
    UnsupportedGeneration,
    #[error("invalid provenance JSON: {0}")]
    Json(String),
    #[error(
        "unsupported provenance schema; expected {expected} version 1, received version {version}"
    )]
    UnsupportedSchema {
        expected: &'static str,
        version: u32,
    },
    #[error("{field} must contain non-empty valid text")]
    InvalidText { field: &'static str },
    #[error("{field} requires {actual}, exceeding budget {limit}")]
    BudgetExceeded {
        field: &'static str,
        actual: u64,
        limit: u64,
    },
    #[error("duplicate source identity at entry {index}")]
    DuplicateSource { index: usize },
    #[error("duplicate target identity at entry {index}")]
    DuplicateTarget { index: usize },
    #[error("duplicate source dependency at entry {index}")]
    DuplicateDependency { index: usize },
    #[error("import outcome {index} is inconsistent: {reason}")]
    InvalidOutcome { index: usize, reason: &'static str },
    #[error("import statistics disagree with declared records: {field}")]
    InconsistentStatistics { field: &'static str },
    #[error("provenance arithmetic overflow: {field}")]
    ArithmeticOverflow { field: &'static str },
}

struct Meter<'a> {
    limits: &'a ProvenanceLimits,
    text_bytes: u64,
}

impl<'a> Meter<'a> {
    fn new(limits: &'a ProvenanceLimits) -> Self {
        Self {
            limits,
            text_bytes: 0,
        }
    }

    fn schema(
        &mut self,
        id: &str,
        version: u32,
        expected: &'static str,
    ) -> Result<(), ProvenanceError> {
        self.identifier("schema_id", id)?;
        if id != expected || version != PROVENANCE_SCHEMA_VERSION {
            return Err(ProvenanceError::UnsupportedSchema { expected, version });
        }
        Ok(())
    }

    fn source(&mut self, source: &SourceIdentity) -> Result<(), ProvenanceError> {
        self.identifier("source.project_namespace", &source.project_namespace)?;
        let id = match &source.object {
            SourceObjectIdentity::Persistent { id } | SourceObjectIdentity::Sidecar { id } => id,
        };
        self.identifier("source.object.id", id)
    }

    fn target(&mut self, target: &SourceTarget) -> Result<(), ProvenanceError> {
        if let Some(local_id) = &target.local_id {
            self.text(
                "target.local_id",
                local_id,
                self.limits.max_local_id_bytes,
                false,
            )?;
        }
        Ok(())
    }

    fn identifier(&mut self, field: &'static str, value: &str) -> Result<(), ProvenanceError> {
        self.text(field, value, self.limits.max_identifier_bytes, false)
    }

    fn prose(&mut self, field: &'static str, value: &str) -> Result<(), ProvenanceError> {
        self.text(field, value, self.limits.max_text_field_bytes, true)
    }

    fn text(
        &mut self,
        field: &'static str,
        value: &str,
        limit: usize,
        multiline: bool,
    ) -> Result<(), ProvenanceError> {
        count(field, value.len(), limit)?;
        if value.trim().is_empty()
            || value
                .chars()
                .any(|ch| ch.is_control() && !(multiline && matches!(ch, '\n' | '\t')))
        {
            return Err(ProvenanceError::InvalidText { field });
        }
        self.text_bytes = self.text_bytes.checked_add(value.len() as u64).ok_or(
            ProvenanceError::ArithmeticOverflow {
                field: "total_text_bytes",
            },
        )?;
        bounded(
            "total_text_bytes",
            self.text_bytes,
            self.limits.max_total_text_bytes,
        )
    }
}

fn count(field: &'static str, actual: usize, limit: usize) -> Result<(), ProvenanceError> {
    bounded(field, actual as u64, limit as u64)
}

fn bounded(field: &'static str, actual: u64, limit: u64) -> Result<(), ProvenanceError> {
    if actual > limit {
        Err(ProvenanceError::BudgetExceeded {
            field,
            actual,
            limit,
        })
    } else {
        Ok(())
    }
}
