//! Project-owned UI root: immutable validated base, persistent full ID membership,
//! and the existing embedded Blueprint reducer. No view owns author history.
use crate::{
    UiNodeId,
    layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode},
    property_effect::{self as effect, PropertyBatch, PropertyEffect, budget, invalid},
};
use cell_project::{
    ProjectCommandError, ProjectDocumentBytes, ProjectDomainAssetReference,
    ProjectDomainDeltaResult, ProjectDomainWorkingState,
};
use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticValue};
use db::AssetId;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Domain budgets are independent from the unchanged 8 MiB UI body budget.
/// Complete NodeUpdated metadata remains present in the semantic Diff.
pub const MAX_PROPERTY_EFFECT_BYTES: usize = 64 * 1024;
pub const MAX_PROPERTY_DIFF_BYTES: usize = 128 * 1024;
pub const MAX_PROPERTY_BATCH_DIFF_BYTES: usize = 1024 * 1024;
#[path = "authoring_effect.rs"]
pub(crate) mod authoring_effect;
#[path = "current_bindings.rs"]
mod current_bindings;
#[path = "current_curves.rs"]
mod current_curves;
#[path = "current_query.rs"]
pub(crate) mod current_query;
#[path = "current_tree.rs"]
mod current_tree;
#[path = "current_validation.rs"]
mod current_validation;
#[path = "structure_effect.rs"]
mod structure_effect;
use structure_effect::is_structure_operation;
pub(crate) use structure_effect::needs_structure_record;
pub use structure_effect::{MAX_STRUCTURE_DIFF_BYTES, MAX_STRUCTURE_EFFECT_BYTES};

// Registered widget parsing uses the same public diagnostic as the full Adapter.
fn validation_error(error: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(
        cell_project::ProjectErrorCode::AdapterFailure,
        error.to_string(),
    )
}

/// Closed-history codec admission. Exact old values, host/template identities
/// and relation validity remain the owning transition's responsibility.
pub(crate) fn validate_persisted_ui_delta(
    asset: AssetId,
    schema: &str,
    delta: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if schema != crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA {
        return Err(invalid("persistent UI working schema differs"));
    }
    match delta.get("schema_id").and_then(serde_json::Value::as_str) {
        Some(authoring_effect::UI_AUTHORING_EFFECT_SCHEMA) => {
            authoring_effect::validate_persisted(asset, delta)
        }
        Some(effect::UI_PROPERTY_RECORDS_SCHEMA) => {
            if serde_json::to_vec(delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
                return Err(budget("persistent UI property effect exceeds 64 KiB"));
            }
            let batch: PropertyBatch = serde_json::from_value(delta.clone()).map_err(invalid)?;
            if batch.schema_id != effect::UI_PROPERTY_RECORDS_SCHEMA
                || batch.schema_version != 1
                || batch.asset != asset
                || batch.edits.is_empty()
                || batch.edits.len() > crate::author_commands::MAX_PROPERTY_EDITS
            {
                return Err(invalid("persistent UI property owner/shape differs"));
            }
            if batch.edits.iter().all(|e| e.before == e.after) {
                return Err(invalid("unchanged UI property record cannot persist"));
            }
            let mut seen = BTreeSet::new();
            for edit in &batch.edits {
                let id = effect::node_ref(asset, &edit.target)?;
                if !seen.insert((id, &edit.property)) {
                    return Err(invalid("persistent UI property effect repeats a field"));
                }
                effect::validate_value(&edit.property, &edit.before)?;
                effect::validate_value(&edit.property, &edit.after)?;
            }
            Ok(())
        }
        _ => Err(invalid(
            "unregistered UI history schema: a current typed record discriminator is required",
        )),
    }
}

/// Numeric work observations for deterministic same-thread QA windows. They do
/// not include text, paths, or IDs. Full materialization is an explicit boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct UiAuthorWorkStats {
    pub authoring_prepares: u64,
    pub authoring_transitions: u64,
    pub authoring_persisted_decodes: u64,
    pub cold_opens: u64,
    pub full_decodes: u64,
    pub full_encodes: u64,
    pub full_encode_measurements: u64,
    pub materializations: u64,
    pub full_layout_clones: u64,
    pub local_validations: u64,
    pub property_prepares: u64,
    pub fallback_host_sensitive: u64,
    pub fallback_plot_sensitive: u64,
    pub fallback_structural: u64,
    pub fallback_large_effect: u64,
    pub fallback_root_metadata: u64,
}
#[path = "author_work_observation.rs"]
mod author_work_observation;
pub use author_work_observation::{UiAuthorWorkCapture, UiAuthorWorkSnapshot};
thread_local! {
    static WORK:std::cell::Cell<UiAuthorWorkStats>=std::cell::Cell::new(UiAuthorWorkStats::default());
    static LOCAL_OBSERVATION:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
}
pub fn author_work_stats() -> UiAuthorWorkStats {
    WORK.with(std::cell::Cell::get)
}
/// Starts/resets an explicitly enabled same-thread QA window only. Native GUI
/// uses UiAuthorWorkCapture instead, because work crosses worker threads.
pub fn reset_author_work_stats() {
    WORK.with(|s| s.set(UiAuthorWorkStats::default()));
    LOCAL_OBSERVATION.with(|s| s.set(true));
}
pub fn stop_author_work_stats() {
    LOCAL_OBSERVATION.with(|s| s.set(false));
}
pub(crate) fn record_work(update: impl Fn(&mut UiAuthorWorkStats)) {
    if LOCAL_OBSERVATION.with(std::cell::Cell::get) {
        WORK.with(|s| {
            let mut value = s.get();
            update(&mut value);
            s.set(value);
        });
    }
    author_work_observation::record(update);
}

/// Borrow literal object keys without JSON Pointer unescaping allocations.
trait UiObjectPath {
    fn field_path(&self, path: &str) -> Option<&serde_json::Value>;
}
impl UiObjectPath for serde_json::Value {
    fn field_path(&self, path: &str) -> Option<&Self> {
        path.strip_prefix('/')?
            .split('/')
            .try_fold(self, |parent, key| parent.get(key))
    }
}
use blueprint_definition::author_collections::{
    CollectionEditStats, MapIter, PersistentAuthorMap as Map,
};

#[derive(Clone)]
enum UiNodeImage {
    Baseline,
    Current(Arc<UiLayoutNode>),
    Retired,
}
#[derive(Clone)]
struct UiNodes<'a> {
    entries: MapIter<'a, UiNodeId, UiNodeImage>,
    state: &'a UiOwningWorking,
    remaining: usize,
}
impl<'a> Iterator for UiNodes<'a> {
    type Item = &'a UiLayoutNode;
    fn next(&mut self) -> Option<Self::Item> {
        for (id, image) in self.entries.by_ref() {
            if matches!(image, UiNodeImage::Retired) {
                continue;
            }
            self.remaining -= 1;
            return Some(self.state.node(*id).expect("live UI membership"));
        }
        None
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}
impl ExactSizeIterator for UiNodes<'_> {}
pub const UI_OWNING_WORKING_COMPONENT: &str = "cell.ui.owning-working.v1";

struct OpeningRuleSuccess {
    owner: AssetId,
    digest: db::BlobId,
    canonical_bytes: usize,
    rules: crate::project_adapter::retained_open_proof::RuleKey,
}

/// Borrow the exact original Definition token. Opening preparation accepts no
/// caller-provided substitute. Unrelated arrays and maps remain raw slices.
pub(crate) fn inline_source(bytes: &[u8]) -> Result<Option<&[u8]>, ProjectCommandError> {
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Host<'a> {
        #[serde(borrow)]
        attachment: Option<Slot<'a>>,
    }
    #[derive(Deserialize)]
    struct Slot<'a> {
        #[serde(borrow)]
        source: Source<'a>,
    }
    #[derive(Deserialize)]
    struct Source<'a> {
        kind: std::borrow::Cow<'a, str>,
        #[serde(borrow)]
        definition: &'a serde_json::value::RawValue,
    }
    let host: Host<'_> = serde_json::from_slice(bytes).map_err(invalid)?;
    Ok(host
        .attachment
        .and_then(|a| (a.source.kind == "inline").then_some(a.source.definition.get().as_bytes())))
}
type AttachmentRoot =
    blueprint_editor::attachment_working::AttachmentWorking<crate::behavior::UiBehaviorTarget>;
#[derive(Clone, Copy)]
pub(crate) struct SeedOpening {
    pub(crate) retained: u64,
    pub(crate) open: cell_project::ProjectDomainWorkingStateOpenUpperBound,
    pub(crate) shape: blueprint_editor::BlueprintDefinitionWitnessShape,
}
pub struct UiOwningWorking {
    asset: AssetId,
    base: Arc<LayoutDocument>,
    nodes: Map<UiNodeId, UiNodeImage>,
    live_nodes: usize,
    mounts: usize,
    collection_edit_stats: CollectionEditStats,
    names: Map<Arc<str>, UiNodeId>,
    single_public_parents: Arc<BTreeSet<UiNodeId>>,
    attachment: Option<AttachmentRoot>,
    environment: Arc<blueprint_editor::BlueprintDefinitionEnvironment>,
    seed_open: Arc<std::sync::OnceLock<SeedOpening>>,
    references: Arc<Vec<ProjectDomainAssetReference>>,
    stylesheet: Option<Arc<str>>,
    curves: current_curves::Curves,
    bindings: current_bindings::Bindings,
    style_shape: eui::declarative::StyleSheetShape,
    styles: Arc<eui::StyleSheet>,
    text_bytes: usize,
    ui_bytes: usize,
    initial_embedded_bytes: usize,
    base_native: u64,
    tree: current_tree::CurrentTreeIndex,
    full_metadata: crate::project_adapter::domain_full::UiFullMetadata,
    /// 派生的一槽 no-op 证明；每个新的不可变作者根重新建立，不进入正文或历史。
    authoring_noop: std::sync::Mutex<Option<authoring_effect::AuthoringNoopWitness>>,
    // 只由完整Adapter opener专线末尾发行；值Clone/derived不继承。
    opening_rule_success: std::sync::OnceLock<OpeningRuleSuccess>,
}
impl Clone for UiOwningWorking {
    fn clone(&self) -> Self {
        Self {
            asset: self.asset,
            base: self.base.clone(),
            nodes: self.nodes.clone(),
            live_nodes: self.live_nodes,
            mounts: self.mounts,
            collection_edit_stats: self.collection_edit_stats,
            names: self.names.clone(),
            single_public_parents: self.single_public_parents.clone(),
            attachment: self.attachment.clone(),
            environment: self.environment.clone(),
            seed_open: self.seed_open.clone(),
            references: self.references.clone(),
            stylesheet: self.stylesheet.clone(),
            curves: self.curves.clone(),
            bindings: self.bindings.clone(),
            style_shape: self.style_shape,
            styles: self.styles.clone(),
            text_bytes: self.text_bytes,
            ui_bytes: self.ui_bytes,
            initial_embedded_bytes: self.initial_embedded_bytes,
            base_native: self.base_native,
            tree: self.tree.clone(),
            full_metadata: self.full_metadata.clone(),
            authoring_noop: std::sync::Mutex::new(None),
            opening_rule_success: std::sync::OnceLock::new(),
        }
    }
}
impl UiOwningWorking {
    fn encode_current(
        &self,
        capacity: Option<usize>,
    ) -> Result<(Vec<u8>, usize), eui::layout::LayoutError> {
        record_work(|s| s.materializations += 1);
        if self.attachment.is_some() {
            crate::blueprint_incremental::count_encode();
        }
        let attachment = self.attachment.as_ref().map(AttachmentRoot::materialize);
        let curves = self.curves.iter().cloned().collect::<Vec<_>>();
        let bindings = self.bindings.iter().cloned().collect::<Vec<_>>();
        crate::author_codec::encode_current_shell(
            &self.base,
            self.nodes(),
            attachment.as_ref(),
            None,
            self.stylesheet(),
            &curves,
            &bindings,
            LayoutBudget::default().max_bytes,
            capacity,
        )
    }
    /// 与原trait encode共用全部current/embedded/attachment分支，只更改Vec初始容量。
    pub(crate) fn encode_retained_validation(
        &self,
        capacity: usize,
    ) -> Result<(Vec<u8>, usize), eui::layout::LayoutError> {
        // A retained source check must not initialize a new cached child
        // projection in the previous immutable root.
        let transient = self
            .nodes
            .iter()
            .filter_map(|(id, _)| self.raw_or_project(*id))
            .collect::<Vec<_>>();
        let attachment = self.attachment.as_ref().map(AttachmentRoot::materialize);
        let curves = self.curves.iter().cloned().collect::<Vec<_>>();
        let bindings = self.bindings.iter().cloned().collect::<Vec<_>>();
        crate::author_codec::encode_current_shell(
            &self.base,
            transient.iter().map(|n| n.as_ref()),
            attachment.as_ref(),
            None,
            self.stylesheet(),
            &curves,
            &bindings,
            LayoutBudget::default().max_bytes,
            Some(capacity),
        )
    }
    #[cfg(test)]
    pub(crate) fn open(
        asset: AssetId,
        bytes: &[u8],
        document: LayoutDocument,
        references: Vec<ProjectDomainAssetReference>,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Self::open_in(
            asset,
            bytes,
            document,
            references,
            None,
            LayoutBudget::default(),
            Arc::new(blueprint_editor::BlueprintDefinitionEnvironment::default()),
            Default::default(),
        )
    }
    /// 唯一完整opener专线：不可替换opaque输入中的owner/raw/Doc/refs。
    pub(crate) fn open_completed(
        input: crate::project_adapter::FullyValidatedOpening<'_>,
        environment: Arc<blueprint_editor::BlueprintDefinitionEnvironment>,
        seed_open: Arc<std::sync::OnceLock<SeedOpening>>,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let (asset, raw, document, references, rules, budget) = input.into_parts();
        Self::open_in(
            asset,
            raw,
            document,
            references,
            rules,
            budget,
            environment,
            seed_open,
        )
    }
    fn open_in(
        asset: AssetId,
        bytes: &[u8],
        document: LayoutDocument,
        references: Vec<ProjectDomainAssetReference>,
        rules: Option<crate::project_adapter::retained_open_proof::RuleKey>,
        budget: LayoutBudget,
        environment: Arc<blueprint_editor::BlueprintDefinitionEnvironment>,
        seed_open: Arc<std::sync::OnceLock<SeedOpening>>,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        record_work(|s| s.cold_opens += 1);
        let mut base = document;
        if base.attachment.is_some() {
            crate::blueprint_incremental::count_cold();
        }
        let mut names = Map::default();
        let mut nodes = Map::default();
        for node in base.nodes.values() {
            names = names
                .inserted(Arc::<str>::from(node.name.as_str()), node.id)
                .0;
            // Complete membership without duplicating every cold node payload.
            nodes = nodes.inserted(node.id, UiNodeImage::Baseline).0;
        }
        let styles = Arc::new(eui::StyleSheet::parse(&base.stylesheet).map_err(invalid)?);
        let text_bytes = base.title.len()
            + base.stylesheet.len()
            + base.nodes.values().map(effect::text_len).sum::<usize>();
        // 闭集无embedded且Doc不可替换：下面baseline membership恰为该Doc完整
        // ID集合，之后不再改author字段。原测量视图与新root当前nodes/attachment
        // 完全相同；只替换原sink，不额外Vec或serializer遍历。
        let (ui_bytes, canonical_matches) = if rules.is_some() {
            crate::author_codec::measured_len_nodes_compare(
                &base,
                base.nodes.values(),
                base.attachment.as_ref(),
                None,
                budget.max_bytes,
                bytes,
            )
            .map_err(invalid)?
        } else {
            (
                crate::author_codec::measured_len_nodes(
                    &base,
                    base.nodes.values(),
                    base.attachment.as_ref(),
                    None,
                    LayoutBudget::default().max_bytes,
                )
                .map_err(invalid)?,
                false,
            )
        };
        let full_metadata =
            crate::project_adapter::domain_full::UiFullMetadata::from_document(&base, &references)?;
        let tree = current_tree::CurrentTreeIndex::open(&base);
        let curves = current_curves::Curves::open(&std::mem::take(&mut base.plot_curves))?;
        let bindings =
            current_bindings::Bindings::open(&std::mem::take(&mut base.property_bindings))?;
        let live_nodes = base.nodes.len();
        let mounts = base
            .nodes
            .values()
            .filter(|n| n.resource_instance.is_some())
            .count();
        let key = |target: &crate::behavior::UiBehaviorTarget| target.node().into_raw();
        let attachment = base
            .attachment
            .take()
            .map(|a| match a.source {
                blueprint_definition::BehaviorSource::Shared {
                    resource,
                    definition,
                } => {
                    AttachmentRoot::from_shared(asset, a.slot_id, resource, definition, a.slot, key)
                }
                blueprint_definition::BehaviorSource::Inline { .. } => {
                    let exact = inline_source(bytes)?
                        .ok_or_else(|| invalid("inline Definition token missing"))?;
                    AttachmentRoot::from_inline(
                        a.slot_id,
                        environment.open(asset, exact)?,
                        a.slot,
                        key,
                    )
                }
            })
            .transpose()?;
        let initial_embedded_bytes = attachment
            .as_ref()
            .map_or(0, Self::attachment_dynamic_bytes);
        let single_public_parents = Arc::new(
            base.public_slots
                .values()
                .filter(|slot| slot.cardinality == cell_ui::UiSlotCardinality::Single)
                .map(|slot| slot.target)
                .collect(),
        );
        let base_native = tree.baseline_native(&base, &references);
        let base = Arc::new(base);
        let root = Self {
            asset,
            base,
            nodes,
            live_nodes,
            mounts,
            collection_edit_stats: CollectionEditStats::default(),
            names,
            single_public_parents,
            attachment,
            environment,
            seed_open,
            references: Arc::new(references),
            stylesheet: None,
            curves,
            bindings,
            style_shape: styles.authoring_shape().map_err(invalid)?,
            styles,
            text_bytes,
            ui_bytes,
            initial_embedded_bytes,
            base_native,
            tree,
            authoring_noop: std::sync::Mutex::new(None),
            opening_rule_success: std::sync::OnceLock::new(),
            full_metadata,
        };
        // 所有root构造/metadata/预算成功后才消费原writer的完整比较结果。
        // 非canonical仍是原合法root，只不发行证明；普通open从来没有rules。
        // 没有额外serializer/输出buffer；比较和这一次完整hash属于原预付全文
        // work与原opening成功保守work，未授予work退款。proof槽另计retained。
        if let Some(rules) = rules.filter(|_| canonical_matches) {
            if root.attachment.is_none()
                && root.references.is_empty()
                && root.full_metadata.supported()
                && root.total_bytes()? == bytes.len()
                && root.schema() == rules.schema()
            {
                let _ = root.opening_rule_success.set(OpeningRuleSuccess {
                    owner: asset,
                    digest: db::BlobId::for_bytes(bytes),
                    canonical_bytes: bytes.len(),
                    rules,
                });
            }
        }
        Ok(Arc::new(root))
    }
    pub(crate) fn opening_rule_match(
        &self,
        owner: AssetId,
        bytes: &[u8],
        current: crate::project_adapter::retained_open_proof::RuleKey,
    ) -> Option<db::BlobId> {
        let proof = self.opening_rule_success.get()?;
        if self.asset != owner
            || proof.owner != owner
            || proof.rules != current
            || self.schema() != current.schema()
            || proof.canonical_bytes != bytes.len()
            || self.total_bytes().ok()? != bytes.len()
            || self.attachment.is_some()
            || !self.references.is_empty()
        {
            return None;
        }
        let actual = db::BlobId::for_bytes(bytes);
        (actual == proof.digest).then_some(actual)
    }
    #[cfg(test)]
    pub(crate) fn has_opening_rule_success(&self) -> bool {
        self.opening_rule_success.get().is_some()
    }
    pub fn node(&self, id: UiNodeId) -> Option<&UiLayoutNode> {
        Some(self.tree.project_node(self.raw_node(id)?))
    }
    pub(crate) fn raw_or_project(
        &self,
        id: UiNodeId,
    ) -> Option<std::borrow::Cow<'_, UiLayoutNode>> {
        Some(self.tree.borrow_or_project(self.raw_node(id)?))
    }
    #[cfg(test)]
    pub(crate) fn projected_rows_for_test(&self) -> usize {
        self.tree.projected_rows()
    }
    pub(crate) fn raw_node(&self, id: UiNodeId) -> Option<&UiLayoutNode> {
        match self.nodes.get(&id)? {
            UiNodeImage::Baseline => self.base.nodes.get(&id),
            UiNodeImage::Current(node) => Some(node.as_ref()),
            UiNodeImage::Retired => None,
        }
    }
    pub fn root(&self) -> UiNodeId {
        self.base.root
    }
    pub fn stylesheet(&self) -> &str {
        self.stylesheet.as_deref().unwrap_or(&self.base.stylesheet)
    }
    pub(crate) fn full_metadata(&self) -> &crate::project_adapter::domain_full::UiFullMetadata {
        &self.full_metadata
    }
    pub(crate) fn owning_asset(&self) -> AssetId {
        self.asset
    }
    pub(crate) fn local_property_node(
        &self,
        reference: &cell_semantics::SemanticRef,
    ) -> Option<&UiLayoutNode> {
        self.raw_node(effect::widget_id(self.asset, reference)?)
    }
    pub fn nodes(&self) -> impl Clone + ExactSizeIterator<Item = &UiLayoutNode> {
        UiNodes {
            entries: self.nodes.iter(),
            state: self,
            remaining: self.live_nodes,
        }
    }
    pub(crate) fn opening_curve_paths(
        edits: usize,
        params: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        current_curves::Curves::default().paths_upper(edits, 0, params)
    }
    pub(crate) fn opening_binding_paths(
        edits: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        current_bindings::Bindings::default().paths_upper(edits)
    }
    pub(crate) fn opening_live_upper(n: usize) -> Result<u64, ProjectCommandError> {
        let nodes = Map::<UiNodeId, UiNodeImage>::default()
            .insert_value_upper()
            .map_err(|_| budget("UI membership allocation"))?
            .retained_shallow_bytes;
        let names = Map::<Arc<str>, UiNodeId>::default()
            .insert_value_upper()
            .map_err(|_| budget("UI name allocation"))?
            .retained_shallow_bytes;
        Ok(current_tree::CurrentTreeIndex::cache_live_upper(n)? + (nodes + names) * n as u64)
    }
    pub(crate) fn opening_paths_upper(
        n: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        current_tree::CurrentTreeIndex::cache_opening_upper(n)?
            .checked_add(
                Map::<UiNodeId, UiNodeImage>::default()
                    .insert_values_upper(n)
                    .map_err(|_| budget("UI membership opening paths"))?,
            )
            .and_then(|p| {
                p.checked_add(Map::<Arc<str>, UiNodeId>::default().insert_values_upper(n)?)
            })
            .map_err(|_| budget("UI opening path overflow"))
    }
    pub(crate) fn is_replaceable_default(&self, id: UiNodeId) -> bool {
        self.tree
            .parent(id)
            .is_some_and(|parent| self.single_public_parents.contains(&parent))
    }
    fn validate_public_default(&self, id: UiNodeId) -> Result<(), ProjectCommandError> {
        if self.is_replaceable_default(id) {
            let node = self
                .raw_node(id)
                .ok_or_else(|| invalid("missing public Slot default"))?;
            if node.resource_instance.is_some()
                || !matches!(node.tag.as_str(), "AnchorPanel" | "OverlayPanel")
                || !node.text.is_empty()
                || !node.attributes.is_empty()
                || self.tree.degree(id) != 0
                || self
                    .attachment
                    .as_ref()
                    .is_some_and(|a| a.bindings_for_target(id.into_raw()).next().is_some())
            {
                return Err(invalid(
                    "public Single Slot default must be an empty unbound panel",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn current_semantic_registry(
        &self,
    ) -> Option<&blueprint_editor::BlueprintNodeRegistry> {
        self.environment.semantic_registry().ok()
    }
    pub(crate) fn current_host_specs(
        &self,
    ) -> Option<&[blueprint_editor::behavior::HostOperationSpec]> {
        self.environment.host_specs().ok()
    }
    pub(crate) fn host_callback_upper(
        &self,
        key: cell_id::CellId,
        checks: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let levels = self.nodes.height() + self.names.height() + 1;
        let attr = self
            .raw_node(UiNodeId::from_raw(key))
            .and_then(|n| n.attributes.get("password"))
            .map_or(0, |v| v.len() as u64);
        // The largest concrete host schema has seven ports. Account for the
        // returned vector, names, typed reference construction and diagnostics.
        let schema = crate::behavior::max_event_schema_native();
        let stage = checks
            .checked_mul(schema + 4 * (128 + 64))
            .ok_or_else(|| budget("UI host callback staging overflow"))?;
        let work = checks
            .checked_mul(schema + attr + 16 * levels as u64 + 512)
            .ok_or_else(|| budget("UI host lookup overflow"))?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: work,
            staged_bytes: stage,
            resident_bytes: stage,
        })
    }
    fn handler_shape(
        &self,
        r: &SemanticActionRequest,
    ) -> Result<(u64, u64, u64), ProjectCommandError> {
        let host = crate::behavior::UiBehaviorHost {
            asset: Some(self.asset),
            document: self,
        };
        if let Some(SemanticValue::Text(event)) = r.arguments.get("behavior.host_event") {
            let target = match r.arguments.get("behavior.target") {
                Some(SemanticValue::Reference(v)) => {
                    Some(crate::behavior::UiBehaviorTarget::Widget {
                        node: self
                            .local_property_node(v)
                            .ok_or_else(|| invalid("foreign event target"))?
                            .id,
                    })
                }
                None | Some(SemanticValue::Null) => None,
                _ => return Err(invalid("invalid event target")),
            };
            host.event_shape(event, target.as_ref())
        } else {
            let Some(SemanticValue::Reference(reference)) = r.arguments.get("behavior.event")
            else {
                return Err(invalid("event source required"));
            };
            let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                &reference.identity
            else {
                return Err(invalid("event requires qualified path"));
            };
            if *document != self.asset.into_raw() {
                return Err(invalid("foreign event source"));
            }
            let id = path
                .as_str()
                .rsplit('/')
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| invalid("invalid event identifier"))?;
            let event = self
                .definition()
                .and_then(|d| d.event(id))
                .ok_or_else(|| invalid("event not in current Definition"))?;
            Ok((
                event.parameters.len() as u64,
                event.parameters.iter().map(|v| v.name.len() as u64).sum(),
                256,
            ))
        }
    }
    fn quote_work(&self, stylesheet: bool, input: u64) -> Result<u64, ProjectCommandError> {
        let count = self.nodes.len() as u64 + 1;
        let levels = (self.nodes.height() + self.names.height() + 4) as u64;
        if stylesheet {
            let source = self.text_bytes as u64 + self.stylesheet().len() as u64 + count * 64;
            return input
                .checked_add(
                    source
                        .checked_mul(input.max(self.stylesheet().len() as u64) + levels)
                        .ok_or_else(|| budget("UI CSS quote-work overflow"))?,
                )
                .ok_or_else(|| budget("UI CSS quote-work overflow"));
        }
        let width = levels * 8;
        input
            .checked_mul(width)
            .ok_or_else(|| budget("UI record quote-work overflow"))
    }
    fn complete_quote_work(&self, base: u64, edits: u64) -> Result<u64, ProjectCommandError> {
        // Field quotes can visit every real Grid edge of its target to check
        // a changed percentage basis. No such edge scan exists for other kinds.
        let grid = (self.tree.grid_edges() as u64)
            .checked_mul(edits)
            .and_then(|n| n.checked_mul(4096 + 16 * (self.nodes.height() + 4) as u64))
            .ok_or_else(|| budget("UI Grid quote-work overflow"))?;
        base.checked_add(grid)
            .ok_or_else(|| budget("UI quote-work overflow"))
    }
    fn retirement_quote_work(&self, roots: u64) -> Result<u64, ProjectCommandError> {
        if roots == 0
            || self.curves.is_empty()
                && self.bindings.is_empty()
                && self
                    .attachment
                    .as_ref()
                    .is_none_or(|a| a.slot_counts().2 == 0)
        {
            return Ok(0);
        }
        let paths = (self.nodes.height() + 4) as u64;
        let tree = (self.live_nodes as u64)
            .checked_mul(96 * paths)
            .ok_or_else(|| budget("UI retirement lookup work"))?;
        let slots = self
            .attachment
            .as_ref()
            .map(AttachmentRoot::slot_quote_scan_upper)
            .transpose()?
            .unwrap_or(0);
        let curves = (self.curves.record_count() + self.bindings.record_count()) as u64
            * (32 * 64 + 256);
        roots
            .checked_mul(
                tree.checked_add(slots)
                    .and_then(|v| v.checked_add(curves))
                    .ok_or_else(|| budget("UI retirement charge overflow"))?,
            )
            .ok_or_else(|| budget("UI retirement quote work overflow"))
    }
    fn refresh_shell_metadata(&mut self) {
        self.full_metadata.note_attachment(
            self.attachment.is_some(),
            !self.references.is_empty(),
            !self.base.public_slots.is_empty(),
            !self.curves.is_empty() || !self.bindings.is_empty(),
            self.stylesheet.as_deref().unwrap_or(&self.base.stylesheet),
        )
    }
    fn definition(&self) -> Option<&blueprint_editor::BlueprintWorkingDefinition> {
        self.attachment.as_ref()?.working_definition()
    }
    fn attachment_dynamic_bytes(root: &AttachmentRoot) -> usize {
        root.slot_exact_bytes() as usize
            + root
                .working_definition()
                .and_then(|d| d.attachment_encoded_upper())
                .unwrap_or(0)
    }
    fn total_bytes(&self) -> Result<usize, ProjectCommandError> {
        if self.mounts == 0
            && self.tree.rendered_nodes(self.root()) > LayoutBudget::default().max_nodes
        {
            return Err(budget("UI lowered node count exceeds layout limit"));
        }
        let current = self
            .attachment
            .as_ref()
            .map_or(0, Self::attachment_dynamic_bytes);
        self.ui_bytes
            .checked_add(current)
            .and_then(|n| n.checked_sub(self.initial_embedded_bytes))
            .filter(|n| *n <= LayoutBudget::default().max_bytes)
            .ok_or_else(|| budget("UI byte budget exceeded"))
    }
    pub(crate) fn field_change_paths_upper(
        &self,
        id: UiNodeId,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        self.tree
            .field_change_upper(id)?
            .checked_add(
                self.nodes
                    .replace_value_upper(&id)
                    .map_err(|_| budget("UI property path allocation overflow"))?,
            )
            .and_then(|v| v.checked_add(self.names.operations_upper(1, 0, 1)?))
            .map_err(|_| budget("UI property path allocation overflow"))
    }
    fn parse(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Vec<(UiNodeId, String, SemanticValue)>, ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(cell_project::ProjectCommandError::new(
                cell_project::ProjectErrorCode::RevisionConflict,
                "UI edit requires exact author revision",
            ));
        }
        if request.dry_run {
            return Err(invalid("semantic dry-run must use ProjectCommandRequest"));
        }
        let id = effect::node_ref(self.asset, &request.target)?;
        if self.raw_node(id).is_none() {
            return Err(invalid("UI widget does not exist"));
        }
        let key = |s: &str| s.parse::<cell_semantics::SemanticName>().unwrap();
        if request.operation.as_str() == "ui.property_set" {
            let mut pending = request.arguments.values().collect::<Vec<_>>();
            let mut visited = 0usize;
            while let Some(value) = pending.pop() {
                visited += 1;
                if visited > 32768 {
                    return Err(budget("UI argument value budget exceeded"));
                }
                match value {
                    SemanticValue::Reference(reference) => {
                        let id = effect::node_ref(self.asset, reference)?;
                        if self.raw_node(id).is_none() {
                            return Err(invalid("UI argument target missing"));
                        }
                    }
                    SemanticValue::List(values) => pending.extend(values),
                    SemanticValue::Object(values) => pending.extend(values.values()),
                    _ => {}
                }
            }
            let Some(SemanticValue::Text(property)) =
                request.arguments.get(&key("ui.property_name"))
            else {
                return Err(invalid("UI property name must be Text"));
            };
            let value = request
                .arguments
                .get(&key("ui.property_value"))
                .ok_or_else(|| invalid("UI property value missing"))?;
            return Ok(vec![(id, property.clone(), value.clone())]);
        }
        if request.arguments.len() != 1 {
            return Err(invalid("ui.properties_set requires only ui.edits"));
        }
        let Some(SemanticValue::List(values)) = request.arguments.get(&key("ui.edits")) else {
            return Err(invalid("ui.edits must be a list"));
        };
        if values.is_empty() || values.len() > crate::author_commands::MAX_PROPERTY_EDITS {
            return Err(budget("UI property batch requires 1..=256 edits"));
        }
        let mut edits = Vec::with_capacity(values.len());
        for value in values {
            let SemanticValue::Object(fields) = value else {
                return Err(invalid("UI property edit must be an object"));
            };
            if fields.len() != 3 {
                return Err(invalid("UI property edit requires exactly three fields"));
            }
            let Some(SemanticValue::Reference(reference)) = fields.get(&key("ui.node")) else {
                return Err(invalid("UI property edit requires complete WidgetRef"));
            };
            let Some(SemanticValue::Text(property)) = fields.get(&key("ui.property_name")) else {
                return Err(invalid("UI property name must be Text"));
            };
            let value = fields
                .get(&key("ui.property_value"))
                .ok_or_else(|| invalid("UI property value missing"))?;
            let id = effect::node_ref(self.asset, reference)?;
            if self.raw_node(id).is_none() {
                return Err(invalid("UI batch target does not exist"));
            }
            edits.push((id, property.clone(), value.clone()));
        }
        let plan = edits
            .iter()
            .map(
                |(node, property, value)| crate::author_commands::UiPropertyEdit {
                    node: *node,
                    property: property.clone(),
                    value: value.clone(),
                },
            )
            .collect();
        crate::author_commands::UiAuthorCommandPlan::properties_set(Some(self.asset), plan)
            .map_err(|error| {
                cell_project::ProjectCommandError::new(
                    if error.code == cell_project::ProjectSessionErrorCode::BudgetExceeded {
                        cell_project::ProjectErrorCode::BudgetExceeded
                    } else {
                        cell_project::ProjectErrorCode::InvalidRequest
                    },
                    error.message,
                )
            })?;
        Ok(edits)
    }
    fn install_node_changes(
        &mut self,
        changes: &BTreeMap<UiNodeId, Option<UiLayoutNode>>,
    ) -> Result<(), ProjectCommandError> {
        // Resolve all old names first so a batch may exchange or restore them.
        for id in changes.keys() {
            if let Some(old) = self.raw_node(*id) {
                let key = self
                    .names
                    .get_key_value_borrowed(old.name.as_str())
                    .ok_or_else(|| invalid("UI membership name index missing"))?
                    .0;
                self.names = self.names.removed(key).0;
            }
        }
        for (id, new) in changes {
            // Edges are a separate contributor, including retired children's
            // incoming and outgoing slots. Count just the canonical widget shell.
            let old = self.raw_node(*id).map(|old| current_tree::node_shell(old));
            if let Some(old) = &old {
                self.ui_bytes = self
                    .ui_bytes
                    .checked_sub(crate::author_codec::node_member_bytes(old).map_err(invalid)?)
                    .ok_or_else(|| budget("UI node size underflow"))?;
                self.text_bytes -= effect::text_len(old);
                self.live_nodes -= 1;
            }
            let image = if let Some(new) = new {
                if new.id != *id
                    || new.name.is_empty()
                    || self
                        .names
                        .get_key_value_borrowed(new.name.as_str())
                        .is_some()
                {
                    return Err(invalid("invalid UI node identity or duplicate name"));
                }
                self.names = self
                    .names
                    .inserted(Arc::<str>::from(new.name.as_str()), *id)
                    .0;
                self.ui_bytes = self
                    .ui_bytes
                    .checked_add(crate::author_codec::node_member_bytes(new).map_err(invalid)?)
                    .ok_or_else(|| budget("UI node size overflow"))?;
                self.text_bytes += effect::text_len(new);
                self.live_nodes += 1;
                UiNodeImage::Current(Arc::new(new.clone()))
            } else {
                UiNodeImage::Retired
            };
            self.nodes = self.nodes.inserted(*id, image).0;
            self.tree.replace_fields(old.as_ref(), new.as_ref())?;
            self.full_metadata.update_node(old.as_ref(), new.as_ref())?;
        }
        let limits = LayoutBudget::default();
        if self.live_nodes > limits.max_nodes || self.text_bytes > limits.max_text_bytes {
            return Err(budget("UI node or text budget exceeded"));
        }
        self.total_bytes()?;
        Ok(())
    }
    fn apply_batch(
        &self,
        batch: &PropertyBatch,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if batch.schema_id != effect::UI_PROPERTY_RECORDS_SCHEMA
            || batch.schema_version != 1
            || batch.asset != self.asset
            || batch.edits.is_empty()
            || batch.edits.len() > 256
        {
            return Err(invalid("UI property effect scope or shape differs"));
        }
        let mut seen = BTreeSet::new();
        let mut changed = BTreeMap::<UiNodeId, UiLayoutNode>::new();
        for edit in &batch.edits {
            let id = effect::node_ref(self.asset, &edit.target)?;
            if !seen.insert((id, edit.property.clone())) {
                return Err(invalid("duplicate UI property effect"));
            }
            let node = if let Some(node) = changed.get_mut(&id) {
                node
            } else {
                let node = current_tree::node_shell(
                    self.raw_node(id)
                        .ok_or_else(|| invalid("UI delta target missing"))?,
                );
                changed.entry(id).or_insert(node)
            };
            let (old, new) = if reverse {
                (&edit.after, &edit.before)
            } else {
                (&edit.before, &edit.after)
            };
            if effect::read(node, &edit.property)? != *old {
                return Err(invalid("UI delta exact old value differs"));
            }
            effect::write(node, &edit.property, new)?;
        }
        let mut next = self.clone();
        next.collection_edit_stats = CollectionEditStats::default();
        // Preserve the full reducer's final uniqueness semantics: the final
        // candidate is validated atomically, so exchanging two names is legal.
        for id in changed.keys() {
            let old = self
                .raw_node(*id)
                .ok_or_else(|| invalid("UI working node missing"))?;
            let key = next
                .names
                .get_key_value_borrowed(old.name.as_str())
                .ok_or_else(|| invalid("UI membership name index missing"))?
                .0;
            let (names, stats) = next.names.removed(key);
            next.names = names;
            next.collection_edit_stats = next
                .collection_edit_stats
                .checked_add(stats)
                .map_err(|_| budget("collection work overflow"))?;
        }
        for (id, node) in &changed {
            if next
                .names
                .get_key_value_borrowed(node.name.as_str())
                .is_some()
            {
                return Err(invalid("UI names must be unique"));
            }
            let (names, stats) = next
                .names
                .inserted(Arc::<str>::from(node.name.as_str()), *id);
            next.names = names;
            next.collection_edit_stats = next
                .collection_edit_stats
                .checked_add(stats)
                .map_err(|_| budget("collection work overflow"))?;
            let old = self
                .raw_node(*id)
                .ok_or_else(|| invalid("UI working node missing"))?;
            next.full_metadata.update_node(Some(old), Some(node))?;
            next.tree.replace_fields(Some(old), Some(node))?;
            next.text_bytes = next
                .text_bytes
                .checked_sub(effect::text_len(old))
                .ok_or_else(|| budget("UI text byte underflow"))?;
            next.ui_bytes = next
                .ui_bytes
                .checked_sub(effect::json_len(old)?)
                .and_then(|n| n.checked_add(effect::json_len(node).ok()?))
                .ok_or_else(|| budget("UI JSON byte overflow"))?;
            let (nodes, stats) = next
                .nodes
                .inserted(*id, UiNodeImage::Current(Arc::new(node.clone())));
            next.nodes = nodes;
            next.collection_edit_stats = next
                .collection_edit_stats
                .checked_add(stats)
                .map_err(|_| budget("collection work overflow"))?;
        }
        for node in changed.values() {
            next.validate_public_default(node.id)?;
            next.validate_fields(node.id)?;
            if !node.visible && self.raw_node(node.id).is_some_and(|old| old.visible) {
                next.validate_visibility_depth(node.id)?;
                next.validate_part_count(node.id)?;
            }
            next.text_bytes = next
                .text_bytes
                .checked_add(effect::text_len(node))
                .ok_or_else(|| budget("UI text byte overflow"))?;
        }
        if let Some(a) = &next.attachment {
            a.validate_affected_host(
                &crate::behavior::UiBehaviorHost {
                    asset: Some(next.asset),
                    document: &next,
                },
                changed.keys().map(|id| id.into_raw()),
                None,
                None,
            )?;
        }
        if next.text_bytes > LayoutBudget::default().max_text_bytes {
            return Err(budget("UI cumulative text budget exceeded"));
        }
        next.total_bytes()?;
        Ok(next)
    }

    fn property_batch(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        mut read_before: impl FnMut(&UiLayoutNode, &str) -> Result<SemanticValue, ProjectCommandError>,
    ) -> Result<Option<(PropertyBatch, serde_json::Value)>, ProjectCommandError> {
        let edits = self.parse(revision, request)?;
        if edits.iter().any(|(_, key, _)| {
            key.strip_prefix("attribute.")
                .is_some_and(|key| !crate::project_adapter::domain_full::attribute_supported(key))
        }) {
            record_work(|s| s.fallback_host_sensitive += 1);
            return Ok(None);
        }
        if serde_json::to_vec(&request.arguments)
            .map_err(invalid)?
            .len()
            > MAX_PROPERTY_EFFECT_BYTES
        {
            record_work(|s| s.fallback_large_effect += 1);
            return Ok(None);
        }
        let batch = PropertyBatch {
            schema_id: effect::UI_PROPERTY_RECORDS_SCHEMA.into(),
            schema_version: 1,
            asset: self.asset,
            edits: edits
                .into_iter()
                .map(|(id, property, after)| {
                    Ok(PropertyEffect {
                        target: crate::widget_ref(self.asset, id),
                        before: read_before(self.raw_node(id).unwrap(), &property)?,
                        property,
                        after,
                    })
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        };
        let delta = serde_json::to_value(&batch).map_err(invalid)?;
        if serde_json::to_vec(&delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
            record_work(|s| s.fallback_large_effect += 1);
            return Ok(None);
        }
        Ok(Some((batch, delta)))
    }
}
impl ProjectDomainWorkingState for UiOwningWorking {
    fn preparation_metrics(&self) -> Option<cell_project::ProjectDomainPreparationMetrics> {
        let mut metrics = self
            .full_metadata
            .preparation_metrics(self.total_bytes().ok()? as u64)?;
        // inline OnceLock槽增大每个RootArc，不仅Some才占空间；原upper仍保守覆盖。
        metrics.retained_bytes = metrics
            .retained_bytes
            .checked_add(std::mem::size_of::<std::sync::OnceLock<OpeningRuleSuccess>>() as u64)?;
        Some(metrics)
    }
    fn schema(&self) -> &str {
        crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        if schema == UI_OWNING_WORKING_COMPONENT {
            return Some(self);
        }
        (schema == self.schema())
            .then(|| self.definition())
            .flatten()
            .map(|d| d as &dyn std::any::Any)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.total_bytes().expect("validated UI root budget")
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if asset != self.asset {
            return Err(invalid("UI owning asset differs"));
        }
        if !matches!(
            request.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        ) {
            if authoring_effect::handles(request.operation.as_str()) {
                return Err(invalid(
                    "UI authoring requires the original confirmed Project context",
                ));
            }
            return Ok(None);
        }
        record_work(|s| s.property_prepares += 1);
        let Some((batch, delta)) = self.property_batch(revision, request, effect::read)? else {
            return Ok(None);
        };
        let _validated = self.apply_batch(&batch, false)?;
        let (diff, reverse_diff) = authoring_effect::property_records(&batch)?;
        let diff_budget = if request.operation.as_str() == "ui.properties_set" {
            MAX_PROPERTY_BATCH_DIFF_BYTES
        } else {
            MAX_PROPERTY_DIFF_BYTES
        };
        if serde_json::to_vec(&(&diff, &reverse_diff))
            .map_err(invalid)?
            .len()
            > diff_budget
        {
            record_work(|s| s.fallback_large_effect += 1);
            return Ok(None);
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta,
            diff,
            reverse_diff,
        }))
    }
    fn prepare_action_with_context(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !authoring_effect::handles(request.operation.as_str()) {
            return self.prepare_action(asset, revision, request);
        }
        self.prepare_authoring(asset, revision, request, context)
    }
    fn prepare_quote_work_upper(
        &self,
        request: &SemanticActionRequest,
        input: u64,
    ) -> Result<u64, ProjectCommandError> {
        use authoring_effect::current_budget::copy;
        let op = request.operation.as_str();
        if copy::handles(op) {
            return copy::work(self, input);
        }
        if request.operation.as_str() == blueprint_editor::behavior::graph_actions::OPERATION
            && let Some(def) = self.definition()
        {
            let steps = match request.arguments.get("behavior.actions") {
                Some(SemanticValue::List(v)) => v.len(),
                _ => 0,
            };
            // Blueprint's step forecast and the final attachment Host quote
            // each inspect addressed source rows and their incident edges.
            return def
                .sequence_quote_work_upper(steps, input)?
                .checked_mul(2)
                .ok_or_else(|| budget("sequence and final-host quote work overflow"));
        }
        let mut base = self.quote_work(request.operation.as_str() == "ui.stylesheet_set", input)?;
        if request.operation.as_str() == "blueprint.library_call_create"
            && let Some(d) = self.definition()
        {
            base = base
                .checked_add(d.library_quote_work_upper(input)?)
                .ok_or_else(|| budget("UI library quote-work overflow"))?;
        }
        let edits = match request.operation.as_str() {
            "ui.property_set" => 1,
            "ui.properties_set" => match request.arguments.get("ui.edits") {
                Some(SemanticValue::List(v)) => v.len().min(256) as u64,
                _ => 0,
            },
            _ => 0,
        };
        let removed = match request.operation.as_str() {
            "ui.widget_replace_content" => 1,
            "ui.widget_delete" => match request.arguments.get("ui.nodes") {
                Some(SemanticValue::List(ids)) => ids.len() as u64,
                _ => 1,
            },
            _ => 0,
        };
        self.complete_quote_work(base, edits)?
            .checked_add(self.retirement_quote_work(removed)?)
            .ok_or_else(|| budget("UI preparation quote work overflow"))
    }
    fn transition_quote_work_upper(
        &self,
        delta: &serde_json::Value,
        _reverse: bool,
        input: u64,
    ) -> Result<u64, ProjectCommandError> {
        use authoring_effect::current_budget::copy;
        if copy::receipt_operation(delta).is_some() {
            return copy::work(self, input);
        }
        if let Some(sequence) = delta.field_path("/plan/edit/delta/definition_sequence")
            && let Some(def) = self.definition()
        {
            let steps = sequence
                .get("steps")
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len);
            let original_steps = delta
                .field_path("/request/arguments/behavior.actions/value")
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len);
            if original_steps.max(steps) > blueprint_editor::behavior::graph_actions::MAX_ACTIONS {
                return Err(budget("sequence exceeds action limit"));
            }
            let proof = def.sequence_receipt_quote_work_upper(
                original_steps.max(steps),
                authoring_effect::request_extent_hint(delta)?,
                input,
            )?;
            // Both directions quote the final Host forecast and the
            // retained child allocation from the raw receipt separately.
            let receipt = def.sequence_receipt_quote_work_upper(steps, 0, input)?;
            let total = receipt
                .checked_mul(2)
                .and_then(|work| work.checked_add(proof))
                .ok_or_else(|| budget("sequence and final-host receipt quote work overflow"))?;
            return Ok(total);
        }
        let mut base = self.quote_work(
            delta
                .field_path("/plan/kind")
                .and_then(serde_json::Value::as_str)
                == Some("stylesheet"),
            input,
        )?;
        if delta
            .field_path("/request/operation")
            .and_then(serde_json::Value::as_str)
            == Some("blueprint.library_call_create")
            && let Some(d) = self.definition()
        {
            base = base
                .checked_add(
                    d.library_quote_work_upper(authoring_effect::request_extent_hint(delta)?)?,
                )
                .ok_or_else(|| budget("UI replay library quote-work overflow"))?;
        }
        let edits = delta
            .get("edits")
            .and_then(serde_json::Value::as_array)
            .map_or(0, |v| v.len().min(256) as u64);
        let cleanup = delta
            .field_path("/plan/unbind")
            .is_some_and(|v| !v.is_null())
            || delta
                .field_path("/plan/retired_curves")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|v| !v.is_empty())
            || delta
                .field_path("/plan/retired_bindings")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|v| !v.is_empty());
        let extra = if cleanup {
            self.attachment
                .as_ref()
                .map(AttachmentRoot::slot_quote_scan_upper)
                .transpose()?
                .unwrap_or(0)
        } else {
            0
        };
        self.complete_quote_work(base, edits)?
            .checked_add(extra)
            .ok_or_else(|| budget("UI history quote work overflow"))
    }
    fn prepare_quote_scratch_upper(
        &self,
        request: &SemanticActionRequest,
        input: u64,
    ) -> Result<u64, ProjectCommandError> {
        use authoring_effect::current_budget::copy;
        let op = request.operation.as_str();
        if copy::handles(op) {
            return copy::scratch(op, input, None);
        }
        if request.operation.as_str() == blueprint_editor::behavior::graph_actions::OPERATION {
            let steps = match request.arguments.get("behavior.actions") {
                Some(SemanticValue::List(rows)) => rows.len(),
                _ => 0,
            };
            let graph = blueprint_editor::behavior::graph_actions::quote_scratch_upper(input)?;
            let host =
                blueprint_editor::attachment_working::sequence_final_scratch_upper(steps, input)?;
            // One quota covers cumulative staged allocations across both
            // numeric visitors, even though their roots drop in between.
            graph
                .checked_add(host)
                .ok_or_else(|| budget("sequence quote scratch overflow"))
        } else {
            Ok(0)
        }
    }
    fn transition_quote_scratch_upper(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        input: u64,
    ) -> Result<u64, ProjectCommandError> {
        use authoring_effect::current_budget::copy;
        if let Some(op) = copy::receipt_operation(delta) {
            return copy::scratch(
                op,
                authoring_effect::request_extent_hint(delta)?,
                Some(input),
            );
        }
        if let Some(steps) = delta
            .field_path("/plan/edit/delta/definition_sequence/steps")
            .and_then(serde_json::Value::as_array)
        {
            let graph = blueprint_editor::behavior::graph_actions::transition_quote_scratch_upper(
                authoring_effect::request_extent_hint(delta)?,
                input,
                steps.len(),
                reverse,
            )?;
            let host = blueprint_editor::attachment_working::sequence_final_scratch_upper(
                steps.len(),
                input,
            )?;
            return graph
                .checked_add(host)
                .ok_or_else(|| budget("sequence receipt scratch overflow"));
        }
        if matches!(
            delta
                .field_path("/plan/edit/operation")
                .and_then(serde_json::Value::as_str),
            Some("definition" | "slot")
        ) {
            return blueprint_editor::behavior::graph_actions::request_decode_scratch_upper(
                authoring_effect::request_extent_hint(delta)?,
            );
        }
        Ok(0)
    }
    fn requires_prepare_input_budget_for(&self, request: &SemanticActionRequest) -> bool {
        // CSS and local-property A hooks borrow caller content before prepare.
        // Selection itself reads only the fixed operation tag.
        authoring_effect::OPERATIONS.contains(&request.operation.as_str())
    }
    fn supports_native_typed_source_validation_for(&self, request: &SemanticActionRequest) -> bool {
        authoring_effect::handles(request.operation.as_str())
            || matches!(
                request.operation.as_str(),
                "ui.property_set" | "ui.properties_set"
            )
    }
    fn supports_native_typed_cause_settlement_for(&self, request: &SemanticActionRequest) -> bool {
        // A successful nonempty record producer only returns its owned Delta
        // and paired Diff. Its confirmed identity scope and disposable behavior
        // editor drop synchronously; existing sparse reducers retain their
        // original accounting contract.
        authoring_effect::handles(request.operation.as_str())
            || matches!(
                request.operation.as_str(),
                "ui.property_set" | "ui.properties_set"
            )
    }
    fn prefers_native_typed_cause_settlement_for(&self, request: &SemanticActionRequest) -> bool {
        cell_ui_eui::authoring_catalog_ready()
            && authoring_effect::is_local_operation(request.operation.as_str())
    }
    fn supports_native_hot_typed_settlement_for(&self, request: &SemanticActionRequest) -> bool {
        cell_ui_eui::authoring_catalog_ready()
            && authoring_effect::is_local_operation(request.operation.as_str())
    }
    fn requires_transition_budget_for(&self, delta: &serde_json::Value) -> bool {
        matches!(
            delta.get("schema_id").and_then(serde_json::Value::as_str),
            Some(authoring_effect::UI_AUTHORING_EFFECT_SCHEMA)
                | Some(effect::UI_PROPERTY_RECORDS_SCHEMA)
        )
    }
    fn transition_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        if !self.requires_transition_budget_for(delta) {
            return Ok(None);
        }
        if let Some(bound) =
            authoring_effect::current_transition(self, delta, reverse, encoded_delta_bytes)?
        {
            return Ok(Some(bound.peak));
        }
        Err(invalid("UI history mutation has no measured transition"))
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        let node_unit = Map::<UiNodeId, UiNodeImage>::default()
            .insert_value_upper()
            .ok()?
            .retained_shallow_bytes;
        let name_unit = Map::<Arc<str>, UiNodeId>::default()
            .insert_value_upper()
            .ok()?
            .retained_shallow_bytes;
        let style = self.style_shape;
        let parsed = 2 * style.rules.max(4) * style.rule_size_bytes
            + (2 * style.selector_class_items + 4 * style.rules) * size_of::<String>() as u64
            + style.selector_owned_text_bytes
            + 64 * style.selector_atoms
            + style.declarations.clone_staged_bytes_upper().ok()?;
        [
            self.base_native,
            self.tree.current_node_native(self.root()),
            self.tree.retained_upper().ok()?,
            node_unit * (self.nodes.len() as u64),
            name_unit * (self.names.len() as u64),
            self.full_metadata.scope_native(),
            self.stylesheet
                .as_deref()
                .map_or(0, |s| s.len() as u64 + 64),
            parsed,
            self.curves.retained_upper()?,
            self.bindings.retained_upper()?,
            self.attachment
                .as_ref()
                .map_or(0, AttachmentRoot::slot_retained_upper),
            self.definition()
                .and_then(|d| d.retained_upper())
                .or_else(|| self.environment.retained_upper())
                .unwrap_or(
                    size_of::<blueprint_editor::BlueprintDefinitionEnvironment>() as u64 + 64,
                ),
            self.authoring_noop
                .lock()
                .ok()?
                .as_ref()
                .map_or(0, |w| w.retained_bytes()),
            (self.single_public_parents.len() as u64) * 512,
            size_of::<Self>() as u64 + 512,
        ]
        .into_iter()
        .try_fold(0u64, u64::checked_add)
    }
    fn transition_budget_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTransitionUpperBound>, ProjectCommandError> {
        if let Some(upper) = authoring_effect::current_transition(self, delta, reverse, bytes)? {
            return Ok(Some(upper));
        }
        self.transition_upper_bound(delta, reverse, bytes)
            .map(|v| v.map(Into::into))
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if prepared
            .delta
            .get("schema_id")
            .and_then(serde_json::Value::as_str)
            == Some("cell.ui.authoring_noop")
        {
            return self.check_authoring_noop(asset, revision, request, prepared);
        }
        if prepared
            .delta
            .get("schema_id")
            .and_then(serde_json::Value::as_str)
            == Some(effect::UI_PROPERTY_RECORDS_SCHEMA)
        {
            let Some(reprepared) = self.prepare_action(asset, revision, request)? else {
                return Ok(false);
            };
            Ok(reprepared.delta == prepared.delta
                && reprepared.diff.changes.is_empty()
                && reprepared.reverse_diff.changes.is_empty())
        } else {
            Ok(false)
        }
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if delta.get("schema_id").and_then(serde_json::Value::as_str)
            == Some(authoring_effect::UI_AUTHORING_EFFECT_SCHEMA)
        {
            return self.transition_authoring(delta, reverse);
        }
        if delta.get("schema_id").and_then(serde_json::Value::as_str)
            == Some(effect::UI_PROPERTY_RECORDS_SCHEMA)
        {
            if serde_json::to_vec(delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
                return Err(budget("UI delta exceeds 64 KiB"));
            }
            let batch =
                <PropertyBatch as serde::Deserialize>::deserialize(delta).map_err(invalid)?;
            if batch.edits.iter().all(|v| v.before == v.after) {
                return Err(invalid("no-op property records cannot enter history"));
            }
            Ok(Arc::new(self.apply_batch(&batch, reverse)?))
        } else {
            Err(invalid("unregistered UI history schema"))
        }
    }
    fn encode(&self) -> Vec<u8> {
        self.encode_current(None)
            .map(|(bytes, _)| bytes)
            .expect("validated UI owning root")
    }
}
/// Read-only typed lease. Its immutable root remains exact while newer roots commit.
#[derive(Clone)]
pub struct UiWorkingLayout {
    state: UiOwningWorking,
}
#[cfg(test)]
impl UiWorkingLayout {
    pub(crate) fn has_opening_rule_success_for_test(&self) -> bool {
        self.state.has_opening_rule_success()
    }
}
pub fn project_working_layout(bytes: &ProjectDocumentBytes) -> Option<UiWorkingLayout> {
    let state = bytes.working_state()?;
    let body = state.as_any()?.downcast_ref::<UiOwningWorking>()?;
    Some(UiWorkingLayout {
        state: body.clone(),
    })
}
impl UiWorkingLayout {
    pub fn from_component(component: &dyn std::any::Any) -> Option<Self> {
        Some(Self {
            state: component.downcast_ref::<UiOwningWorking>()?.clone(),
        })
    }

    /// Work of the most recent UI property transition, not a live-byte estimate.
    pub fn collection_edit_stats(&self) -> CollectionEditStats {
        self.state.collection_edit_stats
    }
    pub fn node_count(&self) -> usize {
        self.state.live_nodes
    }
    pub fn node(&self, id: UiNodeId) -> Option<&UiLayoutNode> {
        self.state.node(id)
    }
    pub fn root(&self) -> UiNodeId {
        self.state.root()
    }
    pub fn stylesheet(&self) -> &str {
        self.state.stylesheet()
    }
    pub fn nodes(&self) -> impl Clone + ExactSizeIterator<Item = &UiLayoutNode> {
        self.state.nodes()
    }
    pub fn materialize(&self) -> LayoutDocument {
        self.layout_projection()
    }
}


#[cfg(test)]
mod enabled_diff_tests {
    use super::*;
    #[test]
    fn property_visibility_is_a_complete_canonical_record_change() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(92000);
        let asset = ids.generate();
        let node = ids.generate();
        let batch = PropertyBatch {
            schema_id: effect::UI_PROPERTY_RECORDS_SCHEMA.into(),
            schema_version: 1,
            asset,
            edits: vec![PropertyEffect {
                target: crate::widget_ref(asset, node),
                property: "visible".into(),
                before: SemanticValue::Bool(true),
                after: SemanticValue::Bool(false),
            }],
        };
        let (f, r) = authoring_effect::property_records(&batch).unwrap();
        let old = serde_json::json!({"nodes":[{"id":node,"visible":true}]});
        let new = serde_json::json!({"nodes":[{"id":node,"visible":false}]});
        assert_eq!(
            authoring_effect::record_test_mirror::replay(old.clone(), &f),
            new
        );
        assert_eq!(authoring_effect::record_test_mirror::replay(new, &r), old);
    }
}

#[cfg(test)]
#[path = "current_tree_projection_tests.rs"]
mod current_tree_projection_tests;
