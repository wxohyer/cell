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
#[path = "structure_effect.rs"]
mod structure_effect;
pub(crate) use structure_effect::UI_STRUCTURE_NOOP_SCHEMA;
pub(crate) use structure_effect::is_structure_operation;
pub use structure_effect::{
    MAX_STRUCTURE_DIFF_BYTES, MAX_STRUCTURE_EFFECT_BYTES, UI_STRUCTURE_EFFECT_SCHEMA,
};

// Registered widget parsing uses the same public diagnostic as the full Adapter.
fn validation_error(error: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(
        cell_project::ProjectErrorCode::AdapterFailure,
        error.to_string(),
    )
}

/// New capability-gated semantics for the previously geometry-only Plot host.
pub const PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA: &str = "cell.ui.plot-safe-blueprint-effect.v1";
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PlotSafeBlueprintEffect {
    schema_id: String,
    asset: AssetId,
    target: cell_semantics::SemanticRef,
    blueprint_delta: serde_json::Value,
}

/// Closed-history codec admission. Exact old values, host/template identities
/// and relation validity remain the owning transition's responsibility.
pub(crate) fn validate_persisted_ui_delta(
    asset: AssetId,
    schema: &str,
    delta: &serde_json::Value,
) -> Result<&'static [&'static str], ProjectCommandError> {
    if schema != crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA {
        return Err(invalid("persistent UI working schema differs"));
    }
    match delta.get("schema_id").and_then(serde_json::Value::as_str) {
        Some(UI_STRUCTURE_EFFECT_SCHEMA) => {
            structure_effect::validate_persisted(asset, delta)?;
            Ok(&[effect::UI_AUTHOR_CAPABILITY])
        }
        Some(structure_effect::UI_STRUCTURE_NOOP_SCHEMA) => {
            Err(invalid("UI no-op proof cannot enter persistent history"))
        }
        Some(effect::UI_PROPERTY_EFFECT_SCHEMA) => {
            if serde_json::to_vec(delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
                return Err(budget("persistent UI property effect exceeds 64 KiB"));
            }
            let batch: PropertyBatch = serde_json::from_value(delta.clone()).map_err(invalid)?;
            if batch.schema_id != effect::UI_PROPERTY_EFFECT_SCHEMA
                || batch.asset != asset
                || batch.edits.is_empty()
                || batch.edits.len() > crate::author_commands::MAX_PROPERTY_EDITS
            {
                return Err(invalid("persistent UI property owner/shape differs"));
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
            Ok(&[effect::UI_AUTHOR_CAPABILITY])
        }
        Some(PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA) => {
            if serde_json::to_vec(delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
                return Err(budget("persistent Plot scalar exceeds 64 KiB"));
            }
            let wrapper: PlotSafeBlueprintEffect =
                serde_json::from_value(delta.clone()).map_err(invalid)?;
            let inner_asset: AssetId = serde_json::from_value(
                wrapper
                    .blueprint_delta
                    .get("asset")
                    .cloned()
                    .ok_or_else(|| invalid("persistent Plot inner owner missing"))?,
            )
            .map_err(invalid)?;
            let inner_target: cell_semantics::SemanticRef = serde_json::from_value(
                wrapper
                    .blueprint_delta
                    .get("target")
                    .cloned()
                    .ok_or_else(|| invalid("persistent Plot inner target missing"))?,
            )
            .map_err(invalid)?;
            if wrapper.schema_id != PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA
                || wrapper.asset != asset
                || inner_asset != asset
                || inner_target != wrapper.target
            {
                return Err(invalid("persistent Plot wrapper scope differs"));
            }
            blueprint_editor::validate_persisted_blueprint_delta(asset, &wrapper.blueprint_delta)?;
            let edit = wrapper
                .blueprint_delta
                .get("edit")
                .ok_or_else(|| invalid("persistent Plot scalar edit missing"))?;
            match edit.get("field").and_then(serde_json::Value::as_str) {
                Some("Title") => {}
                Some("Property") => {
                    let before: blueprint_definition::NodeProperty = serde_json::from_value(
                        edit.get("before")
                            .cloned()
                            .ok_or_else(|| invalid("persistent Plot before missing"))?,
                    )
                    .map_err(invalid)?;
                    let after: blueprint_definition::NodeProperty = serde_json::from_value(
                        edit.get("after")
                            .cloned()
                            .ok_or_else(|| invalid("persistent Plot after missing"))?,
                    )
                    .map_err(invalid)?;
                    if !matches!(
                        (before, after),
                        (
                            blueprint_definition::NodeProperty::Float(_),
                            blueprint_definition::NodeProperty::Float(_)
                        ) | (
                            blueprint_definition::NodeProperty::Integer(_),
                            blueprint_definition::NodeProperty::Integer(_)
                        )
                    ) {
                        return Err(invalid("persistent Plot literal type differs"));
                    }
                }
                _ => return Err(invalid("unsupported persistent Plot scalar field")),
            }
            Ok(&[effect::UI_AUTHOR_CAPABILITY])
        }
        Some(_) => Err(invalid("unknown persistent UI delta variant")),
        None => {
            blueprint_editor::validate_persisted_blueprint_delta(asset, delta)?;
            Ok(&[])
        }
    }
}

/// Numeric work observations for deterministic same-thread QA windows. They do
/// not include text, paths, or IDs. Full materialization is an explicit boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct UiAuthorWorkStats {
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

use blueprint_definition::author_collections::{
    CollectionEditStats, MapIter, PersistentAuthorMap as Map,
};

#[derive(Clone)]
enum UiNodeImage {
    Baseline,
    Current(Arc<UiLayoutNode>),
    // Reserved for the explicit structural inverse/retirement path in P2.2.
    #[allow(dead_code)]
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

pub struct UiOwningWorking {
    asset: AssetId,
    base: Arc<LayoutDocument>,
    nodes: Map<UiNodeId, UiNodeImage>,
    live_nodes: usize,
    collection_edit_stats: CollectionEditStats,
    names: Map<String, Option<UiNodeId>>,
    embedded: Option<Arc<dyn ProjectDomainWorkingState>>,
    references: Arc<Vec<ProjectDomainAssetReference>>,
    styles: Arc<eui::StyleSheet>,
    text_bytes: usize,
    ui_bytes: usize,
    initial_embedded_bytes: usize,
    semantic_nodes: Arc<BTreeMap<UiNodeId, cell_semantics::SemanticNode>>,
    full_metadata: crate::project_adapter::domain_full::UiFullMetadata,
    /// 派生的一槽 no-op 证明；每个新的不可变作者根重新建立，不进入正文或历史。
    structure_noop: std::sync::Mutex<Option<structure_effect::StructureNoopWitness>>,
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
            collection_edit_stats: self.collection_edit_stats,
            names: self.names.clone(),
            embedded: self.embedded.clone(),
            references: self.references.clone(),
            styles: self.styles.clone(),
            text_bytes: self.text_bytes,
            ui_bytes: self.ui_bytes,
            initial_embedded_bytes: self.initial_embedded_bytes,
            semantic_nodes: self.semantic_nodes.clone(),
            full_metadata: self.full_metadata.clone(),
            structure_noop: std::sync::Mutex::new(None),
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
        let definition = self
            .embedded
            .as_ref()
            .and_then(|body| blueprint_editor::working_definition_from_state(body.as_ref()))
            .map(|d| d.materialize());
        crate::author_codec::encode_nodes_with_definition_capacity(
            &self.base,
            self.nodes(),
            self.base.attachment.as_ref(),
            definition.as_ref(),
            LayoutBudget::default().max_bytes,
            capacity,
        )
    }
    /// 与原trait encode共用全部current/embedded/attachment分支，只更改Vec初始容量。
    pub(crate) fn encode_retained_validation(
        &self,
        capacity: usize,
    ) -> Result<(Vec<u8>, usize), eui::layout::LayoutError> {
        self.encode_current(Some(capacity))
    }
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
        )
    }
    /// 唯一完整opener专线：不可替换opaque输入中的owner/raw/Doc/refs。
    pub(crate) fn open_completed(
        input: crate::project_adapter::FullyValidatedOpening<'_>,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let (asset, raw, document, references, rules, budget) = input.into_parts();
        Self::open_in(asset, raw, document, references, rules, budget)
    }
    fn open_in(
        asset: AssetId,
        bytes: &[u8],
        document: LayoutDocument,
        references: Vec<ProjectDomainAssetReference>,
        rules: Option<crate::project_adapter::retained_open_proof::RuleKey>,
        budget: LayoutBudget,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        record_work(|s| s.cold_opens += 1);
        let base = Arc::new(document);
        let embedded = crate::blueprint_incremental::open_shared(
            asset,
            bytes,
            base.clone(),
            references.clone(),
        )?;
        let mut names = Map::default();
        let mut nodes = Map::default();
        for node in base.nodes.values() {
            names = names.inserted(node.name.clone(), Some(node.id)).0;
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
        let full_snapshot = crate::UiProjectAdapter::owning_snapshot(asset, &base)?;
        let full_metadata = crate::project_adapter::domain_full::UiFullMetadata::new(
            &base,
            &references,
            &full_snapshot,
        )?;
        let semantic_nodes = Arc::new(
            full_snapshot
                .nodes
                .into_iter()
                .filter_map(|node| {
                    effect::node_ref(asset, &node.reference)
                        .ok()
                        .map(|id| (id, node))
                })
                .collect(),
        );
        let initial_embedded_bytes = embedded
            .as_ref()
            .map_or(0, |e| e.encoded_size_upper_bound());
        let live_nodes = base.nodes.len();
        let root = Self {
            asset,
            base,
            nodes,
            live_nodes,
            collection_edit_stats: CollectionEditStats::default(),
            names,
            embedded: embedded.clone(),
            references: Arc::new(references),
            styles,
            text_bytes,
            ui_bytes,
            initial_embedded_bytes,
            semantic_nodes,
            structure_noop: std::sync::Mutex::new(None),
            opening_rule_success: std::sync::OnceLock::new(),
            full_metadata,
        };
        // 所有root构造/metadata/预算成功后才消费原writer的完整比较结果。
        // 非canonical仍是原合法root，只不发行证明；普通open从来没有rules。
        // 没有额外serializer/输出buffer；比较和这一次完整hash属于原预付全文
        // work与原opening成功保守work，未授予work退款。proof槽另计retained。
        if let Some(rules) = rules.filter(|_| canonical_matches) {
            if root.embedded.is_none()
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
            || self.embedded.is_some()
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
        &self.base.stylesheet
    }
    pub(crate) fn full_metadata(&self) -> &crate::project_adapter::domain_full::UiFullMetadata {
        &self.full_metadata
    }
    pub(crate) fn owning_asset(&self) -> AssetId {
        self.asset
    }
    pub fn nodes(&self) -> impl Clone + ExactSizeIterator<Item = &UiLayoutNode> {
        UiNodes {
            entries: self.nodes.iter(),
            state: self,
            remaining: self.live_nodes,
        }
    }
    fn semantic_node(
        &self,
        node: &UiLayoutNode,
    ) -> Result<cell_semantics::SemanticNode, ProjectCommandError> {
        let mut semantic = self
            .semantic_nodes
            .get(&node.id)
            .ok_or_else(|| invalid("UI semantic baseline missing"))?
            .clone();
        semantic.label = node.name.clone();
        semantic.state.enabled = node.visible;
        for (key, field) in [
            ("ui.attributes", "attribute"),
            ("ui.name", "name"),
            ("ui.text", "text"),
            ("ui.visible", "visible"),
        ] {
            semantic
                .properties
                .get_mut(&key.parse().unwrap())
                .ok_or_else(|| invalid("UI semantic field missing"))?
                .value = effect::property_value(node, field)?;
        }
        if node.tag == "TextInput" {
            let tiny = LayoutDocument::new("", node.clone());
            semantic
                .properties
                .get_mut(&"ui.behavior_events".parse().unwrap())
                .ok_or_else(|| invalid("UI behavior capabilities missing"))?
                .value = crate::behavior::event_capabilities(&tiny, Some(node.id));
        }
        Ok(semantic)
    }
    fn diff_node(
        &self,
        before: &UiLayoutNode,
        after: &UiLayoutNode,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        if before.name != after.name {
            let before = Box::new(self.semantic_node(before)?);
            let after = Box::new(self.semantic_node(after)?);
            return Ok((
                SemanticDiff {
                    changes: vec![cell_semantics::SemanticChange::NodeUpdated {
                        before: before.clone(),
                        after: after.clone(),
                    }],
                },
                SemanticDiff {
                    changes: vec![cell_semantics::SemanticChange::NodeUpdated {
                        before: after,
                        after: before,
                    }],
                },
            ));
        }
        let (mut forward, mut reverse) = effect::diff(self.asset, before, after)?;
        if before.visible != after.visible {
            let target = crate::widget_ref(self.asset, before.id);
            let change = |before, after| cell_semantics::SemanticChange::NodeEnabledChanged {
                target: target.clone(),
                before,
                after,
            };
            forward
                .changes
                .insert(0, change(before.visible, after.visible));
            reverse
                .changes
                .insert(0, change(after.visible, before.visible));
        }
        if before.tag == "TextInput"
            && before.attributes.get("password") != after.attributes.get("password")
        {
            let a = crate::behavior::event_capabilities(
                &LayoutDocument::new("", before.clone()),
                Some(before.id),
            );
            let b = crate::behavior::event_capabilities(
                &LayoutDocument::new("", after.clone()),
                Some(after.id),
            );
            if a != b {
                let before_id = before.id;
                let change = |before, after| cell_semantics::SemanticChange::PropertyChanged {
                    target: crate::widget_ref(self.asset, before_id),
                    property: "ui.behavior_events".parse().unwrap(),
                    before: Some(before),
                    after: Some(after),
                };
                forward.changes.push(change(a.clone(), b.clone()));
                reverse.changes.push(change(b, a));
                let sort = |changes: &mut Vec<cell_semantics::SemanticChange>| {
                    changes.sort_by(|a, b| match (a, b) {
                        (
                            cell_semantics::SemanticChange::PropertyChanged { property: a, .. },
                            cell_semantics::SemanticChange::PropertyChanged { property: b, .. },
                        ) => a.cmp(b),
                        _ => std::cmp::Ordering::Equal,
                    })
                };
                sort(&mut forward.changes);
                sort(&mut reverse.changes);
            }
        }
        Ok((forward, reverse))
    }
    fn plot_effect(
        &self,
        delta: &serde_json::Value,
    ) -> Result<PlotSafeBlueprintEffect, ProjectCommandError> {
        if serde_json::to_vec(delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
            return Err(budget("Plot scalar wrapper exceeds 64 KiB"));
        }
        let effect: PlotSafeBlueprintEffect =
            serde_json::from_value(delta.clone()).map_err(invalid)?;
        if effect.schema_id != PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA
            || effect.asset != self.asset
            || self.base.plot_curves.is_empty()
            || self.embedded.is_none()
        {
            return Err(invalid("Plot scalar wrapper owner/host shape differs"));
        }
        let inner_asset: AssetId = serde_json::from_value(
            effect
                .blueprint_delta
                .get("asset")
                .cloned()
                .ok_or_else(|| invalid("Plot scalar inner owner missing"))?,
        )
        .map_err(invalid)?;
        let inner_target: cell_semantics::SemanticRef = serde_json::from_value(
            effect
                .blueprint_delta
                .get("target")
                .cloned()
                .ok_or_else(|| invalid("Plot scalar inner target missing"))?,
        )
        .map_err(invalid)?;
        if inner_asset != effect.asset
            || inner_target != effect.target
            || effect.blueprint_delta.get("moves").is_some()
        {
            return Err(invalid(
                "Plot scalar wrapper target/owner must exactly pair with a scalar inner delta",
            ));
        }
        Ok(effect)
    }
    fn total_bytes(&self) -> Result<usize, ProjectCommandError> {
        let current = self
            .embedded
            .as_ref()
            .map_or(0, |e| e.encoded_size_upper_bound());
        self.ui_bytes
            .checked_add(current)
            .and_then(|n| n.checked_sub(self.initial_embedded_bytes))
            .filter(|n| *n <= LayoutBudget::default().max_bytes)
            .ok_or_else(|| budget("UI byte budget exceeded"))
    }
    fn validate_node(&self, node: &UiLayoutNode) -> Result<(), ProjectCommandError> {
        record_work(|s| s.local_validations += 1);
        if node.name.is_empty() {
            return Err(invalid("UI names must be nonempty"));
        }
        if node.attributes.len() > LayoutBudget::default().max_attributes_per_node {
            return Err(budget("UI attribute budget exceeded"));
        }
        if node.resource_instance.is_some() {
            return Ok(());
        }
        let mut attributes = node.attributes.clone();
        attributes.insert("id".into(), node.name.clone());
        let registry = cell_ui_eui::author_registry();
        let mut local = eui::UiElement {
            source_key: None,
            tag: node.tag.clone(),
            attributes: attributes.clone(),
            text: node.text.clone(),
            children: Vec::new(),
        };
        registry
            .validate_author_properties(&local)
            .map_err(validation_error)?;
        let resolved = self.styles.resolve(&local).map_err(validation_error)?;
        if resolved.properties().keys().any(|key| {
            cell_ui_eui::lowering::layout_bypass(key)
                && crate::layout_document::bypass_attribute_for(&node.tag, key)
        }) {
            return Err(invalid(
                "effective external layout must remain on parent links",
            ));
        }
        if node.tag == "UniformGridPanel"
            && node
                .attributes
                .get("columns")
                .is_some_and(|v| v.parse::<u32>().map_or(true, |n| n == 0 || n > 65536))
        {
            return Err(invalid("UniformGrid columns must be 1..=65536"));
        }
        // Freeze the actual root's already resolved CSS into a private validation
        // proxy. Neutral Slot leaves must never match unrelated stylesheet rules.
        let validation_styles = eui::StyleSheet::default();
        if !resolved.properties().is_empty() {
            let style = resolved
                .properties()
                .iter()
                .map(|(key, value)| format!("{key}: {value};"))
                .collect::<String>();
            local.attributes.insert("style".into(), style.clone());
            attributes.insert("style".into(), style);
        }
        // Only the edited parent's outgoing Slot rules can change. All original
        // child content/factories and the complete topology remain frozen. Check
        // its real edges against neutral Slot-capable leaves, including Grid's
        // percentage basis and Dock's generated region wrappers.
        use crate::layout_document::EuiSlotExt;
        for link in &node.children {
            let leaf = eui::UiElement {
                source_key: None,
                tag: "OverlayPanel".into(),
                attributes: link.slot.to_attributes(),
                text: String::new(),
                children: Vec::new(),
            };
            local.children.push(
                if let crate::layout_document::StoredSlot::Dock { region, .. } = link.slot {
                    eui::UiElement {
                        source_key: None,
                        tag: region.tag().into(),
                        attributes: link.slot.dock_region_attributes(),
                        text: String::new(),
                        children: vec![leaf],
                    }
                } else {
                    leaf
                },
            );
        }
        let report = eui::validate_layout_document(
            &eui::UiDocument { root: local },
            &validation_styles,
            &registry,
            &eui::Theme::default(),
        );
        if !report.is_valid() {
            return Err(validation_error(
                report
                    .diagnostics
                    .first()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "local UI layout validation budget exceeded".into()),
            ));
        }
        let mut children = Vec::new();
        // The factory's Single topology is frozen. An empty neutral child proves
        // the edited container's local style without traversing author descendants.
        if cell_ui_eui::author_registry()
            .descriptor(&node.tag)
            .is_some_and(|d| matches!(d.child_policy, eui::declarative::WidgetChildPolicy::Single))
        {
            children.push(eui::UiElement {
                source_key: None,
                tag: "OverlayPanel".into(),
                attributes: BTreeMap::new(),
                text: String::new(),
                children: Vec::new(),
            });
        }
        eui::UiDocument {
            root: eui::UiElement {
                source_key: None,
                tag: node.tag.clone(),
                attributes,
                text: node.text.clone(),
                children,
            },
        }
        .validate_authoring(&validation_styles, &registry)
        .map_err(validation_error)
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
        if self.node(id).is_none() {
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
                        if self.node(id).is_none() {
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
            if self.node(id).is_none() {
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
    fn apply_batch(
        &self,
        batch: &PropertyBatch,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if batch.schema_id != effect::UI_PROPERTY_EFFECT_SCHEMA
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
                let node = self
                    .node(id)
                    .ok_or_else(|| invalid("UI delta target missing"))?
                    .clone();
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
            let old = self.node(*id).unwrap();
            let (names, stats) = next.names.removed(&old.name);
            next.names = names;
            next.collection_edit_stats = next
                .collection_edit_stats
                .checked_add(stats)
                .map_err(|_| budget("collection work overflow"))?;
        }
        for (id, node) in &changed {
            if next.names.get(&node.name).is_some_and(Option::is_some) {
                return Err(invalid("UI names must be unique"));
            }
            let (names, stats) = next.names.inserted(node.name.clone(), Some(*id));
            next.names = names;
            next.collection_edit_stats = next
                .collection_edit_stats
                .checked_add(stats)
                .map_err(|_| budget("collection work overflow"))?;
            self.validate_node(node)?;
            let old = self.node(*id).unwrap();
            next.full_metadata.replace_node(
                old,
                node,
                &self.semantic_node(old)?,
                &self.semantic_node(node)?,
            )?;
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
            next.text_bytes = next
                .text_bytes
                .checked_add(effect::text_len(node))
                .ok_or_else(|| budget("UI text byte overflow"))?;
        }
        if next.text_bytes > LayoutBudget::default().max_text_bytes {
            return Err(budget("UI cumulative text budget exceeded"));
        }
        next.total_bytes()?;
        Ok(next)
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
        self.embedded.as_ref().and_then(|body| {
            body.component(schema)
                .or_else(|| (body.schema() == schema).then(|| body.as_any()).flatten())
        })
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
        if is_structure_operation(request.operation.as_str()) {
            return self.prepare_structure(asset, revision, request);
        }
        if !matches!(
            request.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        ) {
            let Some(body) = &self.embedded else {
                return Ok(None);
            };
            let mut prepared = body.prepare_action(asset, revision, request)?;
            if !self.base.plot_curves.is_empty() {
                if let Some(result) = &mut prepared {
                    if result.delta.get("moves").is_none() {
                        result.delta = serde_json::to_value(PlotSafeBlueprintEffect {
                            schema_id: PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA.into(),
                            asset,
                            target: request.target.clone(),
                            blueprint_delta: result.delta.clone(),
                        })
                        .map_err(invalid)?;
                        if serde_json::to_vec(&result.delta).map_err(invalid)?.len()
                            > MAX_PROPERTY_EFFECT_BYTES
                        {
                            record_work(|s| s.fallback_large_effect += 1);
                            return Ok(None);
                        }
                        self.plot_effect(&result.delta)?;
                    }
                } else if !matches!(
                    request.operation.as_str(),
                    "blueprint.node_move" | "blueprint.nodes_move" | "blueprint.organize"
                ) {
                    record_work(|s| s.fallback_plot_sensitive += 1);
                }
            }
            return Ok(prepared);
        }
        record_work(|s| s.property_prepares += 1);
        let edits = self.parse(revision, request)?;
        if edits.iter().any(|(_, key, _)| {
            key.strip_prefix("attribute.").is_some_and(|key| {
                key.starts_with("bind")
                    || key.starts_with("on")
                    || key.starts_with("command")
                    || key.starts_with("source")
                    || matches!(key, "src" | "resource" | "asset" | "url" | "file" | "path")
            })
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
        // A complete NodeUpdated for the owning root includes the complete
        // current attachment. Its Inline image would clone a full Definition;
        // retain the registered complete path instead of a partial/stale Diff.
        if edits
            .iter()
            .any(|(id, key, _)| *id == self.base.root && matches!(key.as_str(), "name" | "visible"))
            && self.embedded.is_some()
        {
            record_work(|s| s.fallback_root_metadata += 1);
            return Ok(None);
        }
        let batch = PropertyBatch {
            schema_id: effect::UI_PROPERTY_EFFECT_SCHEMA.into(),
            asset,
            edits: edits
                .into_iter()
                .map(|(id, property, after)| {
                    Ok(PropertyEffect {
                        target: crate::widget_ref(asset, id),
                        before: effect::read(self.node(id).unwrap(), &property)?,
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
        let next = self.apply_batch(&batch, false)?;
        let mut diff = SemanticDiff {
            changes: Vec::new(),
        };
        let mut reverse_diff = SemanticDiff {
            changes: Vec::new(),
        };
        let ids = batch
            .edits
            .iter()
            .map(|e| effect::node_ref(asset, &e.target))
            .collect::<Result<BTreeSet<_>, _>>()?;
        for id in ids {
            let (a, b) = self.diff_node(self.node(id).unwrap(), next.node(id).unwrap())?;
            diff.changes.extend(a.changes);
            reverse_diff.changes.extend(b.changes);
        }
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
            == Some(structure_effect::UI_STRUCTURE_NOOP_SCHEMA)
        {
            return self.check_structure_noop(asset, revision, request, prepared);
        }
        if prepared
            .delta
            .get("schema_id")
            .and_then(serde_json::Value::as_str)
            == Some(PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA)
        {
            let effect = self.plot_effect(&prepared.delta)?;
            let Some(reprepared) = self.prepare_action(asset, revision, request)? else {
                return Ok(false);
            };
            if reprepared.delta != prepared.delta
                || !reprepared.diff.changes.is_empty()
                || !reprepared.reverse_diff.changes.is_empty()
            {
                return Ok(false);
            }
            let edit = effect
                .blueprint_delta
                .get("edit")
                .ok_or_else(|| invalid("Plot scalar edit missing"))?;
            let before = edit
                .get("before")
                .ok_or_else(|| invalid("Plot scalar before missing"))?;
            let after = edit
                .get("after")
                .ok_or_else(|| invalid("Plot scalar after missing"))?;
            // Exact local JSON bytes distinguish -0.0 from +0.0 and preserve the
            // complete body proof; scalar semantic equality alone is insufficient.
            return Ok(serde_json::to_vec(before).map_err(invalid)?
                == serde_json::to_vec(after).map_err(invalid)?);
        }
        if prepared
            .delta
            .get("schema_id")
            .and_then(serde_json::Value::as_str)
            == Some(effect::UI_PROPERTY_EFFECT_SCHEMA)
        {
            let Some(reprepared) = self.prepare_action(asset, revision, request)? else {
                return Ok(false);
            };
            Ok(reprepared.delta == prepared.delta
                && reprepared.diff.changes.is_empty()
                && reprepared.reverse_diff.changes.is_empty())
        } else {
            match &self.embedded {
                Some(body) => body.is_noop_action(asset, revision, request, prepared),
                None => Ok(false),
            }
        }
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if delta.get("schema_id").and_then(serde_json::Value::as_str)
            == Some(UI_STRUCTURE_EFFECT_SCHEMA)
        {
            return self.transition_structure(delta, reverse);
        }
        if delta.get("schema_id").and_then(serde_json::Value::as_str)
            == Some(effect::UI_PROPERTY_EFFECT_SCHEMA)
        {
            if serde_json::to_vec(delta).map_err(invalid)?.len() > MAX_PROPERTY_EFFECT_BYTES {
                return Err(budget("UI delta exceeds 64 KiB"));
            }
            let batch = serde_json::from_value(delta.clone()).map_err(invalid)?;
            Ok(Arc::new(self.apply_batch(&batch, reverse)?))
        } else {
            if delta.get("schema_id").and_then(serde_json::Value::as_str)
                == Some(PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA)
            {
                let effect = self.plot_effect(delta)?;
                let mut next = self.clone();
                next.collection_edit_stats = CollectionEditStats::default();
                next.embedded = Some(
                    self.embedded
                        .as_ref()
                        .ok_or_else(|| invalid("Plot scalar Inline body missing"))?
                        .transition(&effect.blueprint_delta, reverse)?,
                );
                next.total_bytes()?;
                return Ok(Arc::new(next));
            }
            if delta.get("schema_id").is_some() {
                return Err(invalid("unknown UI property effect schema"));
            }
            if !self.base.plot_curves.is_empty() && delta.get("moves").is_none() {
                return Err(invalid(
                    "legacy Plot-bound history requires an unwrapped geometry move; scalar effects require the P1 wrapper",
                ));
            }
            let mut next = self.clone();
            next.collection_edit_stats = CollectionEditStats::default();
            next.embedded = Some(
                self.embedded
                    .as_ref()
                    .ok_or_else(|| invalid("UI has no embedded definition"))?
                    .transition(delta, reverse)?,
            );
            next.total_bytes()?;
            Ok(Arc::new(next))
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
        record_work(|s| s.materializations += 1);
        let mut document = self.state.base.as_ref().clone();
        document.nodes = self.state.nodes().map(|n| (n.id, n.clone())).collect();
        if let Some(definition) = self
            .state
            .embedded
            .as_ref()
            .and_then(|b| blueprint_editor::working_definition_from_state(b.as_ref()))
        {
            if let Some(attachment) = &mut document.attachment {
                if let blueprint_definition::BehaviorSource::Inline { definition: old } =
                    &mut attachment.source
                {
                    **old = definition.materialize();
                }
            }
        }
        document
    }
}

#[cfg(test)]
#[path = "p2_collections_tests.rs"]
mod p2_collections_tests;

#[cfg(test)]
mod enabled_diff_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_semantics::{SemanticChange, diff_complete_snapshots};
    #[test]
    fn visible_only_owning_diff_matches_complete_projection_in_both_directions() {
        let asset = SequenceIdGenerator::new(907_000_000).generate();
        let before = LayoutDocument::new("enabled", UiLayoutNode::new("Label"));
        let bytes = crate::author_codec::encode_document(&before, usize::MAX).unwrap();
        let body = UiOwningWorking::open(asset, &bytes, before.clone(), Vec::new()).unwrap();
        let state = body
            .as_any()
            .unwrap()
            .downcast_ref::<UiOwningWorking>()
            .unwrap();
        let mut after = before.clone();
        after.nodes.get_mut(&after.root).unwrap().visible = false;
        let (forward, reverse) = state
            .diff_node(&before.nodes[&before.root], &after.nodes[&after.root])
            .unwrap();
        let a = crate::UiProjectAdapter::owning_snapshot(asset, &before).unwrap();
        let b = crate::UiProjectAdapter::owning_snapshot(asset, &after).unwrap();
        assert_eq!(forward, diff_complete_snapshots(&a, &b).unwrap());
        assert_eq!(reverse, diff_complete_snapshots(&b, &a).unwrap());
        assert!(
            matches!(forward.changes.as_slice(), [SemanticChange::NodeEnabledChanged { before: true, after: false, .. }, SemanticChange::PropertyChanged { property, .. }] if property.as_str() == "ui.visible")
        );
        assert!(
            state
                .diff_node(&before.nodes[&before.root], &before.nodes[&before.root])
                .unwrap()
                .0
                .changes
                .is_empty()
        );
        // A simultaneous name change still has a complete replacement row.
        after
            .nodes
            .get_mut(&after.root)
            .unwrap()
            .name
            .push_str(" changed");
        let (forward, _) = state
            .diff_node(&before.nodes[&before.root], &after.nodes[&after.root])
            .unwrap();
        assert!(matches!(
            forward.changes.as_slice(),
            [SemanticChange::NodeUpdated { .. }]
        ));
        assert_eq!(
            forward,
            diff_complete_snapshots(
                &a,
                &crate::UiProjectAdapter::owning_snapshot(asset, &after).unwrap()
            )
            .unwrap()
        );
    }
}
