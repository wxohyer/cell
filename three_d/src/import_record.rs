//! A retained import baseline. Source files belong to this record; generated assets do not point back.
use crate::asset::{
    AssetError, AssetRef, AssetResult, BlobSpan, DataBlock, MAX_BLOB_BYTES, MAX_DESCRIPTOR_BYTES,
    MAX_ITEMS,
};
use crate::provenance::*;
use db::{BlobId, BlobReference};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const IMPORT_RECORD_KIND: &str = "cell.import_record";
pub const HDR_TEXTURE_RECIPE: &str = "hdr.texture.v1";
pub const HDR_TEXTURE_IMPORT_PROFILE: &str = "cell.environment-hdr-rgba16f-v1";

/// Version 1 source fingerprint, independent of newly allocated sidecar identities.
pub fn source_snapshot_digest<'a>(
    files: impl IntoIterator<Item = (&'a str, BlobId, u64)>,
) -> AssetResult<BlobId> {
    let mut entries = BTreeMap::new();
    for (path, digest, len) in files {
        require(
            db::AssetPath::new(path).is_ok() && entries.insert(path, (digest, len)).is_none(),
            "duplicate or invalid snapshot path",
        )?;
        if entries.len() > 4096 {
            return Err(AssetError::Budget);
        }
    }
    let ordered: Vec<_> = entries
        .into_iter()
        .map(|(path, (digest, len))| (path, digest, len))
        .collect();
    Ok(BlobId::for_bytes(&serde_json::to_vec(&ordered)?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFileKind {
    Root,
    Dependency,
    EmbeddedImage,
    Sidecar,
}
impl SourceFileKind {
    fn is_input(self) -> bool {
        matches!(self, Self::Root | Self::Dependency)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFileSnapshot {
    pub kind: SourceFileKind,
    pub source: SourceIdentity,
    pub name: String,
    /// Whole-file digest. Rechecked when reconstructing source bytes for a subsequent conversion.
    pub digest: BlobId,
    pub len: u64,
    pub chunks: Vec<BlobSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLocator {
    /// A location in exactly `snapshot_digest`; it is never a persistent identity by itself.
    pub locator: String,
    pub source: SourceIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRecipe {
    pub format: String,
    pub root_name: String,
    /// Required JSON key: a glTF scene number, or explicit null for the HDR texture profile.
    #[serde(deserialize_with = "required_selected_scene")]
    pub selected_scene: Option<u32>,
    pub snapshot_digest: BlobId,
    pub sidecar: Vec<SourceLocator>,
}

// A custom deserializer without serde(default) keeps missing distinct from explicit null.
fn required_selected_scene<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    Option::<u32>::deserialize(deserializer)
}
fn recipe_scene(recipe: &ImportRecipe) -> AssetResult<Option<u32>> {
    match recipe.format.as_str() {
        "gltf.static.v2" | "gltf.animated.v1" => recipe
            .selected_scene
            .map(Some)
            .ok_or(invalid("glTF recipe requires a selected scene")),
        HDR_TEXTURE_RECIPE => {
            require(
                recipe.selected_scene.is_none(),
                "HDR texture recipe requires explicit null selected_scene",
            )?;
            Ok(None)
        }
        _ => Err(invalid("import recipe profile")),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRecord {
    pub schema_id: String,
    pub schema_version: u32,
    pub recipe: ImportRecipe,
    pub blocks: Vec<DataBlock>,
    pub sources: Vec<SourceFileSnapshot>,
    pub source_map: SourceMap,
    pub report: ImportReport,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedObjectDraft {
    pub source: SourceIdentity,
    /// A candidate binding slot. A real pinned version is required during resolution.
    pub target_slot: Option<String>,
    pub local_id: Option<String>,
    pub fidelity: ImportFidelity,
    pub losses: Vec<ImportLoss>,
    pub required_action: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRecordDraft {
    pub schema_id: String,
    pub schema_version: u32,
    pub recipe: ImportRecipe,
    pub blocks: Vec<DataBlock>,
    pub sources: Vec<SourceFileSnapshot>,
    pub importer: ImporterIdentity,
    pub objects: Vec<ImportedObjectDraft>,
    pub warnings: Vec<ImportWarning>,
    pub budget: ImportBudget,
    pub statistics: ImportStatistics,
}

fn invalid(reason: &'static str) -> AssetError {
    AssetError::Invalid(reason)
}
fn require(value: bool, reason: &'static str) -> AssetResult<()> {
    if value { Ok(()) } else { Err(invalid(reason)) }
}
fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}
fn provenance(error: ProvenanceError) -> AssetError {
    match error {
        ProvenanceError::BudgetExceeded { .. } | ProvenanceError::ArithmeticOverflow { .. } => {
            AssetError::Budget
        }
        ProvenanceError::UnsupportedSchema { .. } => AssetError::Unsupported,
        _ => invalid("import provenance"),
    }
}

impl ImportRecord {
    pub fn decode(bytes: &[u8]) -> AssetResult<Self> {
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(AssetError::Budget);
        }
        let record: Self = serde_json::from_slice(bytes)?;
        record.validate()?;
        Ok(record)
    }
    pub fn encode(&self) -> AssetResult<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() <= MAX_DESCRIPTOR_BYTES {
            return Ok(bytes);
        }
        // Resolved identities can make indentation exceed the descriptor ceiling even
        // when the complete record fits. Preserve every field and the same read limit.
        // Release the expanded buffer before allocating its compact representation.
        drop(bytes);
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(AssetError::Budget);
        }
        Ok(bytes)
    }
    pub fn validate(&self) -> AssetResult<()> {
        if self.schema_id != IMPORT_RECORD_KIND
            || self.schema_version != crate::CURRENT_SCHEMA_VERSION
        {
            return Err(AssetError::Unsupported);
        }
        self.source_map.validate().map_err(provenance)?;
        self.report.validate().map_err(provenance)?;
        let selected_scene = recipe_scene(&self.recipe)?;
        require(
            db::AssetPath::new(&self.recipe.root_name).is_ok(),
            "root source name",
        )?;
        if self.recipe.sidecar.len() > MAX_ITEMS
            || self.sources.len() > 4096
            || self.blocks.len() > MAX_ITEMS
        {
            return Err(AssetError::Budget);
        }
        let root = self
            .sources
            .iter()
            .find(|s| s.kind == SourceFileKind::Root)
            .ok_or(invalid("missing root source"))?;
        let namespace = &root.source.project_namespace;
        let mut locators = BTreeSet::new();
        let mut identities = BTreeSet::new();
        for entry in &self.recipe.sidecar {
            require(
                text(&entry.locator, 1029)
                    && locators.insert(&entry.locator)
                    && identities.insert(&entry.source),
                "duplicate or invalid source locator",
            )?;
            entry.source.validate().map_err(provenance)?;
            require(
                &entry.source.project_namespace == namespace,
                "mixed sidecar namespaces",
            )?;
        }
        if let Some(scene) = selected_scene {
            require(
                locators.contains(&format!("scene/{scene}")),
                "selected scene absent from sidecar",
            )?;
        }
        let blocks: BTreeMap<_, _> = self.blocks.iter().map(|b| (b.role.as_str(), b)).collect();
        require(
            blocks.len() == self.blocks.len(),
            "duplicate source block role",
        )?;
        for block in &self.blocks {
            require(
                text(&block.role, 128)
                    && block.role != "content"
                    && block.len > 0
                    && block.len <= MAX_BLOB_BYTES,
                "source block metadata",
            )?;
        }
        let mut names = BTreeSet::new();
        let mut source_ids = BTreeSet::new();
        let mut used = BTreeSet::new();
        let mut span_count = 0usize;
        let mut source_bytes = 0u64;
        let mut retained_bytes = 0u64;
        for source in &self.sources {
            require(
                db::AssetPath::new(&source.name).is_ok()
                    && names.insert(&source.name)
                    && source_ids.insert(&source.source),
                "duplicate or invalid retained source",
            )?;
            span_count = span_count
                .checked_add(source.chunks.len())
                .ok_or(AssetError::Budget)?;
            if span_count > MAX_ITEMS {
                return Err(AssetError::Budget);
            }
            let mut len = 0u64;
            for chunk in &source.chunks {
                let block = blocks
                    .get(chunk.role.as_str())
                    .ok_or(invalid("missing source block"))?;
                let end = chunk
                    .offset
                    .checked_add(chunk.len)
                    .ok_or(invalid("source span overflow"))?;
                require(chunk.len > 0 && end <= block.len, "source span bounds")?;
                len = len.checked_add(chunk.len).ok_or(AssetError::Budget)?;
                used.insert(chunk.role.as_str());
            }
            if source.chunks.is_empty() {
                require(
                    selected_scene.is_some() && source.len > 0,
                    "omitted source bytes require a non-empty glTF snapshot entry",
                )?;
            } else {
                require(len == source.len, "source length")?;
                retained_bytes = retained_bytes.checked_add(len).ok_or(AssetError::Budget)?;
            }
            source.source.validate().map_err(provenance)?;
            require(
                identities.contains(&source.source),
                "retained source absent from sidecar",
            )?;
            let locator = if source.kind == SourceFileKind::Sidecar {
                "generated/sidecar".into()
            } else {
                format!("file/{}", source.name)
            };
            require(
                self.recipe
                    .sidecar
                    .iter()
                    .any(|entry| entry.locator == locator && entry.source == source.source),
                "retained file identity locator mismatch",
            )?;
            if source.kind.is_input() {
                source_bytes = source_bytes
                    .checked_add(source.len)
                    .ok_or(AssetError::Budget)?;
            }
        }
        require(
            self.sources
                .iter()
                .filter(|s| s.kind == SourceFileKind::Root)
                .count()
                == 1
                && self
                    .sources
                    .iter()
                    .any(|s| s.kind == SourceFileKind::Root && s.name == self.recipe.root_name),
            "root source missing or ambiguous",
        )?;
        require(
            used.len() == blocks.len(),
            "unreferenced retained source block",
        )?;
        require(
            source_bytes == self.report.statistics.input_bytes,
            "source input byte statistics",
        )?;
        require(
            retained_bytes <= self.report.statistics.output_bytes,
            "retained source byte statistics",
        )?;
        let unique_blocks: BTreeMap<_, _> = self.blocks.iter().map(|b| (b.blob, b.len)).collect();
        let unique_bytes = unique_blocks.values().try_fold(0u64, |sum, len| {
            sum.checked_add(*len).ok_or(AssetError::Budget)
        })?;
        require(
            unique_bytes <= self.report.statistics.output_bytes
                && unique_blocks.len() as u64 <= self.report.statistics.output_blobs,
            "retained source block statistics",
        )?;
        let digest = source_snapshot_digest(
            self.sources
                .iter()
                .filter(|s| s.kind.is_input())
                .map(|s| (s.name.as_str(), s.digest, s.len)),
        )?;
        require(
            digest == self.recipe.snapshot_digest,
            "source snapshot fingerprint",
        )?;
        let expected: BTreeMap<_, _> = self
            .sources
            .iter()
            .filter(|s| s.kind.is_input())
            .map(|source| (&source.source, (source.digest, source.len)))
            .collect();
        let actual: BTreeMap<_, _> = self
            .report
            .dependencies
            .iter()
            .map(|source| (&source.source, (source.digest, source.byte_length)))
            .collect();
        require(actual == expected, "source dependency manifest")?;
        for outcome in &self.report.outcomes {
            require(
                identities.contains(&outcome.source),
                "outcome source absent from sidecar",
            )?;
        }
        let expected_targets: BTreeMap<_, _> = self
            .source_map
            .mappings
            .iter()
            .map(|m| (&m.source, &m.target))
            .collect();
        let actual_targets: BTreeMap<_, _> = self
            .report
            .outcomes
            .iter()
            .filter_map(|o| o.target.as_ref().map(|t| (&o.source, t)))
            .collect();
        require(
            expected_targets == actual_targets,
            "source map and import outcomes disagree",
        )?;
        if let Some(selected_scene) = selected_scene {
            let profile_ok = if self.recipe.format == "gltf.animated.v1" {
                matches!(
                    self.report.importer.profile.as_str(),
                    "cell.gltf-animated-v1" | "cell.gltf-animated-punctual-v1"
                )
            } else {
                matches!(
                    self.report.importer.profile.as_str(),
                    "cell.static-gltf-v2" | "cell.gltf-punctual-v1"
                )
            };
            require(profile_ok, "Prefab recipe importer profile")?;
            let lookup = |locator: &str| {
                self.recipe
                    .sidecar
                    .iter()
                    .find(|entry| entry.locator == locator)
                    .map(|entry| &entry.source)
                    .ok_or(invalid("Prefab recipe locator missing"))
            };
            let model_source = lookup(&format!("scene/{selected_scene}"))?;
            let prefab_source = lookup(&format!("generated/prefab/scene/{}", selected_scene))?;
            let model = expected_targets
                .get(model_source)
                .ok_or(invalid("selected Model outcome missing"))?;
            let prefab = expected_targets
                .get(prefab_source)
                .ok_or(invalid("generated Prefab outcome missing"))?;
            require(
                model.local_id.is_none()
                    && prefab.local_id.is_none()
                    && model.asset != prefab.asset,
                "Prefab and Model require distinct root targets",
            )?;
            require(
                self.report.outcomes.iter().any(|outcome| {
                    &outcome.source == prefab_source
                        && outcome.fidelity == ImportFidelity::Exact
                        && outcome.losses.is_empty()
                }),
                "generated Prefab outcome must be exact",
            )?;
        }
        if selected_scene.is_none() {
            require(
                self.report.importer.profile == HDR_TEXTURE_IMPORT_PROFILE,
                "HDR texture importer profile",
            )?;
            require(
                self.sources.len() == 1 && root.kind == SourceFileKind::Root && root.len > 0,
                "HDR texture recipe requires exactly one nonempty root source",
            )?;
            require(
                self.recipe.sidecar.len() == 1
                    && self.recipe.sidecar[0].locator == format!("file/{}", self.recipe.root_name)
                    && self.recipe.sidecar[0].source == root.source,
                "HDR texture recipe requires its single real root-file locator",
            )?;
            require(
                self.source_map.mappings.len() == 1
                    && self.report.outcomes.len() == 1
                    && self.report.statistics.input_objects == 1
                    && self.report.statistics.output_assets == 1,
                "HDR texture recipe requires one converted root outcome",
            )?;
            let target = expected_targets
                .get(&root.source)
                .ok_or(invalid("HDR texture root outcome missing"))?;
            require(
                target.local_id.is_none(),
                "HDR texture target must be an asset root",
            )?;
            require(
                matches!(
                    self.report.outcomes[0].fidelity,
                    ImportFidelity::Exact | ImportFidelity::Approximate
                ),
                "HDR texture outcome must describe the converted radiance texture",
            )?;
            require(
                self.report.warnings.iter().all(|warning| {
                    warning
                        .source
                        .as_ref()
                        .is_none_or(|source| source == &root.source)
                }),
                "HDR texture warning source differs from its root source",
            )?;
        }
        let mut revisions = BTreeMap::new();
        for target in expected_targets.values() {
            let revision = target
                .baseline_revision
                .ok_or(invalid("missing import baseline revision"))?;
            if let Some(before) = revisions.insert(target.asset, revision) {
                require(before == revision, "mixed import baseline revisions")?;
            }
        }
        Ok(())
    }
    pub fn references(&self) -> Vec<AssetRef> {
        let targets: BTreeSet<_> = self
            .source_map
            .mappings
            .iter()
            .map(|m| (m.target.asset, m.target.baseline_revision))
            .collect();
        targets
            .into_iter()
            .map(|(asset, revision)| AssetRef { asset, revision })
            .collect()
    }
    pub fn validate_blob_manifest(&self, manifest: &[BlobReference]) -> AssetResult<()> {
        self.validate()?;
        let supplied: BTreeMap<_, _> = manifest
            .iter()
            .map(|b| (b.role.as_str(), (b.blob, b.len)))
            .collect();
        require(
            supplied.len() == manifest.len() && supplied.len() == self.blocks.len(),
            "import record block count",
        )?;
        for block in &self.blocks {
            require(
                supplied.get(block.role.as_str()) == Some(&(block.blob, block.len)),
                "import record block manifest",
            )?;
        }
        Ok(())
    }
    pub fn validate_blob(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        self.validate()?;
        let block = self
            .blocks
            .iter()
            .find(|b| b.role == role)
            .ok_or(invalid("unknown source role"))?;
        require(
            bytes.len() as u64 == block.len && BlobId::for_bytes(bytes) == block.blob,
            "source block length or digest",
        )
    }
}

impl ImportRecordDraft {
    pub fn decode(bytes: &[u8]) -> AssetResult<Self> {
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(AssetError::Budget);
        }
        let draft: Self = serde_json::from_slice(bytes)?;
        if draft.schema_id != "cell.import_record_draft"
            || draft.schema_version != crate::CURRENT_SCHEMA_VERSION
        {
            return Err(AssetError::Unsupported);
        }
        recipe_scene(&draft.recipe)?;
        Ok(draft)
    }
    pub fn encode(&self) -> AssetResult<Vec<u8>> {
        if self.schema_id != "cell.import_record_draft"
            || self.schema_version != crate::CURRENT_SCHEMA_VERSION
        {
            return Err(AssetError::Unsupported);
        }
        recipe_scene(&self.recipe)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(AssetError::Budget);
        }
        Ok(bytes)
    }
    pub fn resolve(&self, bindings: &BTreeMap<String, AssetRef>) -> AssetResult<ImportRecord> {
        if self.schema_id != "cell.import_record_draft"
            || self.schema_version != crate::CURRENT_SCHEMA_VERSION
        {
            return Err(AssetError::Unsupported);
        }
        recipe_scene(&self.recipe)?;
        if self.objects.len() > MAX_ITEMS {
            return Err(AssetError::Budget);
        }
        let mut source_map = SourceMap::new();
        let mut report = ImportReport::new(self.importer.clone());
        report.budget = self.budget;
        report.statistics = self.statistics;
        report.warnings = self.warnings.clone();
        report.dependencies = self
            .sources
            .iter()
            .filter(|s| s.kind.is_input())
            .map(|source| SourceDependencyDigest {
                source: source.source.clone(),
                digest: source.digest,
                byte_length: source.len,
            })
            .collect();
        let mut used = BTreeSet::new();
        for object in &self.objects {
            let target = if let Some(slot) = &object.target_slot {
                used.insert(slot);
                let reference = bindings
                    .get(slot)
                    .ok_or(invalid("missing baseline candidate binding"))?;
                require(
                    reference.revision.is_some(),
                    "import baseline must pin a revision",
                )?;
                Some(SourceTarget {
                    asset: reference.asset,
                    local_id: object.local_id.clone(),
                    baseline_revision: reference.revision,
                })
            } else {
                require(
                    object.local_id.is_none(),
                    "local source target without asset",
                )?;
                None
            };
            if let Some(target) = &target {
                source_map.mappings.push(SourceMapping {
                    source: object.source.clone(),
                    target: target.clone(),
                });
            }
            report.outcomes.push(ImportOutcome {
                source: object.source.clone(),
                target,
                fidelity: object.fidelity,
                losses: object.losses.clone(),
                required_action: object.required_action.clone(),
            });
        }
        require(used.len() == bindings.len(), "unused baseline binding")?;
        let record = ImportRecord {
            schema_id: IMPORT_RECORD_KIND.into(),
            schema_version: 1,
            recipe: self.recipe.clone(),
            blocks: self.blocks.clone(),
            sources: self.sources.clone(),
            source_map,
            report,
        };
        record.validate()?;
        Ok(record)
    }
}
