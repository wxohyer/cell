use std::collections::{BTreeMap, BTreeSet};

use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainFullImageOpenKind, ProjectDomainFullImageOpening,
    ProjectDomainVerifiedForwardCause, ProjectDomainVerifiedForwardDiffs, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName, SemanticNode,
    SemanticOrigin, SemanticPath, SemanticProperty, SemanticRef, SemanticRelation,
    SemanticSnapshot, SemanticState, SemanticValue,
};
use db::{AssetId, AssetKind};
use serde::Serialize;

use crate::NodeId;
use crate::property_effect::budget;

#[path = "layout_adapter.rs"]
pub(crate) mod layout_adapter;
#[path = "retained_open_proof.rs"]
pub(crate) mod retained_open_proof;
#[path = "retained_open_usage.rs"]
mod retained_open_usage;
pub use layout_adapter::LabelFontPatch;
pub(crate) use layout_adapter::{FullyValidatedOpening, default_widget_text, widget_row};
#[path = "attachment_adapter.rs"]
mod attachment_adapter;
#[path = "domain_full.rs"]
pub(crate) mod domain_full;
#[cfg(test)]
#[path = "domain_full_oracle_tests.rs"]
pub(crate) mod domain_full_oracle_tests;
#[path = "font_edit_cache.rs"]
mod font_edit_cache;
#[path = "resource_relations.rs"]
mod resource_relations;
#[cfg(test)]
#[path = "retained_open_tests.rs"]
mod retained_open_tests;
pub use font_edit_cache::FontEditStats;

pub(crate) fn query_projection_value(
    value: serde_json::Value,
) -> Result<SemanticValue, ProjectCommandError> {
    layout_adapter::json_semantic(value)
}

#[derive(Default)]
pub struct UiProjectAdapter {
    environment: std::sync::Arc<blueprint_editor::BlueprintDefinitionEnvironment>,
    seed_open: std::sync::Arc<std::sync::OnceLock<crate::owning_working::SeedOpening>>,
    ready_environment: std::sync::OnceLock<std::sync::Arc<retained_open_proof::RuleKey>>,
    font_cache: font_edit_cache::FontEditCache,
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    transition_reuse_for_test: Option<bool>,
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    frozen_save_reuse_for_test: Option<bool>,
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    checkpoint_save_reuse_for_test: Option<bool>,
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    saved_image_reuse_for_test: Option<bool>,
    #[cfg(test)]
    body_limit_for_test: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
}
#[cfg(test)]
pub(crate) fn prepared_test_adapter() -> UiProjectAdapter {
    struct Hot([u64; 3]);
    impl cell_project::ProjectDomainPreparationBudget for Hot {
        fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
            for (left, used) in self.0.iter_mut().zip([w, s, r]) {
                *left = left.checked_sub(used).ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "test environment exceeds original Hot pool",
                    )
                })?;
            }
            Ok(())
        }
    }
    let adapter = UiProjectAdapter::new();
    adapter
        .prepare_environment(&mut Hot([256 << 20, 64 << 20, 64 << 20]))
        .unwrap();
    adapter
}
/// Byte-backed queries have no working-root lease. They resolve widget facts
/// against their freshly decoded document and borrow the adapter environment.
struct DecodedQueryNodes<'a> {
    document: &'a crate::layout_document::LayoutDocument,
    environment: &'a blueprint_editor::BlueprintDefinitionEnvironment,
}
impl crate::behavior::UiBehaviorNodes for DecodedQueryNodes<'_> {
    fn widget(&self, id: crate::UiNodeId) -> Option<&crate::layout_document::UiLayoutNode> {
        self.document.node(id)
    }
    fn prepared_host_specs(&self) -> Option<&[blueprint_editor::behavior::HostOperationSpec]> {
        self.environment.host_specs().ok()
    }
    fn prepared_semantic_registry(&self) -> Option<&blueprint_editor::BlueprintNodeRegistry> {
        self.environment.semantic_registry().ok()
    }
}
impl UiProjectAdapter {
    #[cfg(test)]
    fn current_snapshot_base(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let document = self.decode_layout(bytes)?;
        let nodes = self.query_nodes(&document);
        let mut snapshot = layout_adapter::snapshot_in(asset, revision, &document, true, &nodes)?;
        blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
        bound_ui_query_projections(&mut snapshot)?;
        Ok(snapshot)
    }
    #[cfg(test)]
    pub(crate) fn owning_snapshot(
        asset: AssetId,
        document: &crate::layout_document::LayoutDocument,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        layout_adapter::snapshot(asset, 0, document)
    }
    #[cfg(test)]
    pub(crate) fn cached_widget_snapshot(
        asset: AssetId,
        document: &crate::layout_document::LayoutDocument,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        layout_adapter::cached_widget_snapshot(asset, 0, document)
    }
    fn query_nodes<'a>(
        &'a self,
        document: &'a crate::layout_document::LayoutDocument,
    ) -> DecodedQueryNodes<'a> {
        DecodedQueryNodes {
            document,
            environment: &self.environment,
        }
    }
    fn query_layout_document_unbounded(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        revision: u64,
        document: &crate::layout_document::LayoutDocument,
        behavior_nodes: &dyn crate::behavior::UiBehaviorNodes,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot =
            layout_adapter::snapshot_in(asset, revision, document, true, behavior_nodes)?;
        blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
        if let Some(attachment) = document.attachment.as_ref()
            && let Some(definition) = attachment.source.inline_definition()
        {
            let declaration_source = blueprint_definition::DeclarationSource {
                project: project.into_raw(),
                asset: asset.into_raw(),
                definition: definition.id,
                pinned_revision: None,
            };
            blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                &mut snapshot,
                project.into_raw(),
                asset.into_raw(),
                attachment,
                definition,
                declaration_source,
            );
            let exports = resource_relations::exports_value(
                project,
                asset,
                definition,
                Some(declaration_source),
            )?;
            if let Some(root) = snapshot
                .nodes
                .iter_mut()
                .find(|n| n.reference == widget_ref(asset, document.root))
            {
                root.properties.insert(
                    name("ui.constructor_exports"),
                    SemanticProperty {
                        value: exports,
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        Ok(snapshot)
    }

    pub(crate) fn query_layout_document(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        revision: u64,
        document: &crate::layout_document::LayoutDocument,
        behavior_nodes: &dyn crate::behavior::UiBehaviorNodes,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_layout_document_unbounded(
            project,
            asset,
            revision,
            document,
            behavior_nodes,
        )?;
        bound_ui_query_projections(&mut snapshot)?;
        Ok(snapshot)
    }

    pub(crate) fn argument_json(
        value: &SemanticValue,
    ) -> Result<serde_json::Value, ProjectCommandError> {
        layout_adapter::semantic_json(value)
    }
    #[cfg(test)]
    pub(crate) fn with_body_limit_for_test(
        mut self,
        limit: std::sync::Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        self.body_limit_for_test = Some(limit);
        self
    }
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    pub(crate) fn with_checkpoint_save_reuse_for_test(mut self, reuse: bool) -> Self {
        self.checkpoint_save_reuse_for_test = Some(reuse);
        self
    }
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    pub(crate) fn with_saved_image_reuse_for_test(mut self, reuse: bool) -> Self {
        self.saved_image_reuse_for_test = Some(reuse);
        self
    }
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    pub(crate) fn with_frozen_save_reuse_for_test(mut self, reuse: bool) -> Self {
        self.frozen_save_reuse_for_test = Some(reuse);
        self
    }
    #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
    pub(crate) fn with_transition_reuse_for_test(mut self, reuse: bool) -> Self {
        self.transition_reuse_for_test = Some(reuse);
        self
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn initial_root(asset: AssetId) -> NodeId {
        cell_id::NamespacedIdGenerator::new(*asset.as_raw()).derive("ui/document/root")
    }
}

impl ProjectDomainAdapter for UiProjectAdapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn encode_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<cell_project::ProjectDocumentPages, ProjectCommandError> {
        crate::paged_author::project::encode(self, asset, kind, bytes)
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &cell_project::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        let document = crate::paged_author::project::decode_layout(asset, kind, pages)?;
        let budget = crate::layout_document::LayoutBudget::default();
        let raw = crate::author_codec::encode_document(&document, budget.max_bytes)
            .map_err(adapter_error)?;
        let input = FullyValidatedOpening::validate_document(self, asset, &raw, document, budget)?;
        crate::owning_working::UiOwningWorking::open_completed(
            input,
            self.environment.clone(),
            self.seed_open.clone(),
        )
    }

    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<cell_project::ProjectDocumentPageEdit, ProjectCommandError> {
        crate::paged_author::project::prepare_edit(self, asset, revision, source, pages, request)
    }

    fn supports_resource_action(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == "blueprint.library_call_create"
            && !matches!(
                request.arguments.get("blueprint.package_source"),
                None | Some(SemanticValue::Null)
            )
    }

    fn resource_action_sources(
        &self,
        _source: &dyn cell_project::ProjectDomainWorkingState,
        request: &SemanticActionRequest,
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        let package = blueprint_editor::function_library::request_package_source(request)?
            .ok_or_else(|| invalid("UI library creation requires an exact package source"))?;
        Ok(vec![
            blueprint_editor::function_library::package_source_reference(package),
        ])
    }

    fn prepare_document_resource_page_changes(
        &self,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        crate::paged_author::project::prepare_library_call(
            self, revision, source, pages, request, context, sources,
        )
    }

    fn prepare_document_page_changes(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        crate::paged_author::project::prepare_changes(
            asset, revision, source, pages, request, context,
        )
    }

    fn prepare_environment(
        &self,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        if !cell_ui_eui::authoring_catalog_ready() {
            let (work, stage, resident) = cell_ui_eui::authoring_catalog_bootstrap_upper();
            budget.reserve(work, stage, resident)?;
            cell_ui_eui::prepare_authoring_catalog().map_err(adapter_error)?;
        }
        crate::discovery::prepare(budget)?;
        blueprint_editor::behavior::prepare_authoring_environment(budget)?;
        self.environment.prepare(budget)?;
        if self.seed_open.get().is_none() {
            // Same factory field counts and fixed-width typed identities as a
            // confirmed first attachment. No real author identity is reserved.
            budget.reserve(16 * 1024, 16 * 1024, 128)?;
            let fixed = cell_id::CellId::from_bytes([1; 16]).expect("valid codec width marker");
            let seed = blueprint_editor::behavior::deterministic_initial_behavior::<
                crate::behavior::UiBehaviorResource,
                crate::behavior::UiBehaviorTarget,
            >(fixed);
            let raw = serde_json::to_vec(&seed.definition).map_err(adapter_error)?;
            let upper = self.environment.opening_upper(&raw, budget)?;
            let attachment = blueprint_definition::BehaviorAttachment::from_inline(
                blueprint_definition::BehaviorSlotId::from_raw(fixed),
                seed,
            );
            let shape = blueprint_editor::BlueprintDefinitionWitnessShape::from_value(&attachment)?;
            let _ = self.seed_open.set(crate::owning_working::SeedOpening {
                open: upper,
                shape,
                retained: self.environment.new_component_retained_upper(upper)?,
            });
        }
        if self.ready_environment.get().is_none() {
            if let Some(rules) = retained_open_proof::current_rules(self) {
                let bytes = std::mem::size_of_val(&rules) as u64 + 96;
                budget.reserve(bytes, bytes, bytes)?;
                let _ = self.ready_environment.set(std::sync::Arc::new(rules));
            }
        }
        Ok(())
    }
    fn supports_allocation_free_empty_import_blob_validation(&self) -> bool {
        // The default begin hook returns None without reading or retaining
        // the document. Environment preparation keeps its separate charges.
        true
    }
    fn persistence_descriptor(&self) -> Option<cell_project::ProjectDomainPersistenceDescriptor> {
        let max_body_bytes = crate::layout_document::LayoutBudget::default().max_bytes as u64;
        #[cfg(test)]
        let max_body_bytes = self
            .body_limit_for_test
            .as_ref()
            .map_or(max_body_bytes, |limit| {
                limit.load(std::sync::atomic::Ordering::SeqCst)
            });
        Some(cell_project::ProjectDomainPersistenceDescriptor {
            canonical_codec: crate::layout_document::UI_SCHEMA_ID,
            canonical_version: crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION,
            working_schema: crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA,
            delta_version: 1,
            operations: crate::owning_working::authoring_effect::OPERATIONS,
            max_body_bytes,
            max_delta_bytes: crate::owning_working::MAX_STRUCTURE_EFFECT_BYTES as u64,
            max_paired_diff_bytes: crate::owning_working::MAX_STRUCTURE_DIFF_BYTES as u64,
        })
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(64 * 1024)
    }
    fn duplicate_document_size_upper_bound(&self, input_len: usize) -> Option<usize> {
        input_len.checked_mul(2)?.checked_add(4096)
    }
    fn canonical_image_bytes(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let validated = self.decode_layout(bytes)?;
        crate::author_codec::encode_document(
            &validated,
            crate::layout_document::LayoutBudget::default().max_bytes,
        )
        .map_err(adapter_error)
    }
    fn conservative_working_state_open_budget(&self) -> bool {
        true
    }
    fn working_state_open_upper_bound(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>
    {
        domain_full::working_open_upper_in(bytes, budget, Some(&self.environment))
    }
    fn full_image_open_upper_bound(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        kind: ProjectDomainFullImageOpenKind,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>
    {
        domain_full::working_full_open_upper_in(bytes, budget, &self.environment, kind).map(Some)
    }
    fn open_full_image(
        &self,
        asset: AssetId,
        bytes: &[u8],
        kind: ProjectDomainFullImageOpenKind,
    ) -> Result<ProjectDomainFullImageOpening, ProjectCommandError> {
        let input = FullyValidatedOpening::decode(self, asset, bytes)?;
        let canonical = input.canonical_bytes()?;
        let working_state = crate::owning_working::UiOwningWorking::open_completed(
            input,
            self.environment.clone(),
            self.seed_open.clone(),
        )?;
        if kind == ProjectDomainFullImageOpenKind::Exact {
            let maximum = self
                .persistence_descriptor()
                .ok_or_else(|| invalid("UI exact Full descriptor missing"))?
                .max_body_bytes;
            let bound = bytes.len().max(working_state.encoded_size_upper_bound()) as u64;
            let capacity = bound
                .checked_mul(2)
                .and_then(|n| n.checked_add(128))
                .ok_or_else(|| budget("UI exact Full canonical capacity overflow"))?;
            if bytes.is_empty()
                || bound > maximum
                || canonical.is_empty()
                || canonical.len() as u64 > bound
            {
                return Err(invalid("UI exact Full canonical body bound"));
            }
            if canonical.capacity() as u64 > capacity {
                return Err(budget("UI exact Full canonical capacity bound"));
            }
            // A different wire image still goes through the formal decoder and
            // full UI validation. Byte equality reuses this call's raw validation
            // under the same code-owned registry and layout budget.
            if canonical.as_slice() != bytes {
                self.decode_layout(&canonical)?;
            }
        }
        Ok(ProjectDomainFullImageOpening {
            working_state,
            canonical,
        })
    }
    fn full_image_open_retained_root_upper_bound(
        &self,
        asset: AssetId,
        _: ProjectDomainFullImageOpenKind,
        root: &dyn cell_project::ProjectDomainWorkingState,
    ) -> Option<u64> {
        let owning = root
            .as_any()?
            .downcast_ref::<crate::owning_working::UiOwningWorking>()?;
        if owning.owning_asset() != asset
            || root.schema() != crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA
        {
            return None;
        }
        // The environment was admitted before the opener. If an inline
        // definition exists, require its own whole-root evidence as well.
        if let Some(definition) = root.component(root.schema()) {
            definition
                .downcast_ref::<blueprint_editor::BlueprintWorkingDefinition>()?
                .retained_upper()?;
        }
        root.retained_root_upper_bound()
    }
    fn supports_retained_working_state_open(&self) -> bool {
        true
    }
    fn validate_retained_working_state_open(
        &self,
        asset: AssetId,
        bytes: &[u8],
        retained: &dyn cell_project::ProjectDomainWorkingState,
    ) -> Result<Option<(db::BlobId, u64)>, ProjectCommandError> {
        let Some(owning) = retained
            .as_any()
            .and_then(|value| value.downcast_ref::<crate::owning_working::UiOwningWorking>())
        else {
            return Ok(None);
        };
        if owning.owning_asset() != asset {
            return Err(invalid("UI retained opening owner differs"));
        }
        if retained.schema() != crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA
            || !owning.full_metadata().supported()
            || !retained.referenced_assets().is_empty()
        {
            return Ok(None);
        }
        let document = self.decode_layout(bytes)?;
        domain_full::validate_profile(&document)?;
        let (canonical, _) = crate::author_codec::encode_document_with_capacity(
            &document,
            crate::layout_document::LayoutBudget::default().max_bytes,
            bytes.len(),
        )
        .map_err(adapter_error)?;
        let (current, _) = owning
            .encode_retained_validation(bytes.len())
            .map_err(adapter_error)?;
        if canonical != current {
            return Err(invalid("UI retained opening complete author body differs"));
        }
        Ok(Some((
            db::BlobId::for_bytes(&canonical),
            canonical.len() as u64,
        )))
    }
    fn uses_conservative_retained_open_settlement(&self) -> bool {
        true
    }
    fn validate_retained_working_state_open_with_usage(
        &self,
        asset: AssetId,
        bytes: &[u8],
        retained: &dyn cell_project::ProjectDomainWorkingState,
    ) -> Result<Option<cell_project::ProjectDomainRetainedOpenReport>, ProjectCommandError> {
        let Some(owning) = retained
            .as_any()
            .and_then(|value| value.downcast_ref::<crate::owning_working::UiOwningWorking>())
        else {
            return Ok(None);
        };
        if owning.owning_asset() != asset {
            return Err(invalid("UI retained opening owner differs"));
        }
        if retained.schema() != crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA
            || !owning.full_metadata().supported()
            || !retained.referenced_assets().is_empty()
        {
            return Ok(None);
        }
        if let Some(rules) = retained_open_proof::current_rules(self)
            && let Some(digest) = owning.opening_rule_match(asset, bytes, rules)
        {
            let frame = retained_open_proof::check_frame_bytes();
            return Ok(Some(cell_project::ProjectDomainRetainedOpenReport {
                canonical_digest: digest,
                canonical_bytes: bytes.len() as u64,
                usage: Some(cell_project::ProjectDomainRetainedOpenUsage {
                    work_units: 4 * bytes.len() as u64 + frame,
                    staged_bytes: frame,
                }),
            }));
        }
        // Fresh parse, validation and ephemeral canonical projections all belong
        // to this reversible check. No new owner or UI row cache is retained.
        Ok(self
            .validate_retained_working_state_open(asset, bytes, retained)?
            .map(|(canonical_digest, canonical_bytes)| {
                cell_project::ProjectDomainRetainedOpenReport {
                    canonical_digest,
                    canonical_bytes,
                    usage: None,
                }
            }))
    }
    fn typed_action_upper_bound(
        &self,
        asset: AssetId,
        source: &dyn cell_project::ProjectDomainWorkingState,
        _revision: u64,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        if !self.supports_incremental_action(request) {
            return Ok(None);
        }
        let owning = source
            .as_any()
            .and_then(|value| value.downcast_ref::<crate::owning_working::UiOwningWorking>())
            .ok_or_else(|| invalid("UI typed source is not its owning root"))?;
        if owning.owning_asset() != asset {
            return Err(invalid("UI typed source owner differs"));
        }
        if crate::owning_working::authoring_effect::handles(request.operation.as_str()) {
            return crate::owning_working::authoring_effect::typed_upper(
                source,
                request,
                request_bytes,
            )
            .map(Some);
        }
        crate::owning_working::authoring_effect::property_prepare(owning, request, request_bytes)
    }
    // Ordinary author requests only produce current typed records. Full
    // resource images used by project creation, Save or source resolution
    // have independent codec and opening contracts.
    fn validate_full_action(
        &self,
        _asset: AssetId,
        _source: &dyn cell_project::ProjectDomainWorkingState,
        _revision: u64,
        _request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "UI history requires a current typed record",
        ))
    }
    fn supports_ready_cold_material_reuse(&self) -> bool {
        // Core first prepares this same adapter and subsequently requires its
        // exact immutable epoch. The catalog and empty-font author validator
        // are code-owned. No mutable font edit hint participates in opening.
        true
    }
    fn cold_ready_rules_epoch(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        let epoch = self.ready_environment.get()?;
        (retained_open_proof::current_rules(self).as_ref() == Some(epoch.as_ref()))
            .then(|| epoch.clone() as std::sync::Arc<dyn std::any::Any + Send + Sync>)
    }
    fn supports_same_job_delta_transition_reuse(&self) -> bool {
        // Core also requires this exact payload's selective transition contract.
        // Only current local authoring records opt in at the root; legacy UI
        // property/structure families cannot borrow this verification proof.
        #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
        if let Some(reuse) = self.transition_reuse_for_test {
            return reuse;
        }
        true
    }
    fn supports_verified_forward_cause_for(&self, request: &SemanticActionRequest) -> bool {
        crate::owning_working::authoring_effect::forward_cause::supports(request)
    }
    fn verified_forward_cause_upper_bound(
        &self,
        cause: &ProjectDomainVerifiedForwardCause<'_>,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        crate::owning_working::authoring_effect::forward_cause::quote(cause, budget)
    }
    fn verify_forward_cause(
        &self,
        cause: &ProjectDomainVerifiedForwardCause<'_>,
    ) -> Result<ProjectDomainVerifiedForwardDiffs, ProjectCommandError> {
        crate::owning_working::authoring_effect::forward_cause::verify(cause)
    }
    fn supports_same_job_checkpoint_save_reuse(&self) -> bool {
        #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
        if let Some(reuse) = self.checkpoint_save_reuse_for_test {
            return reuse;
        }
        self.cold_ready_rules_epoch().is_some()
    }
    fn supports_same_job_frozen_save_reuse(&self) -> bool {
        #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
        if let Some(reuse) = self.frozen_save_reuse_for_test {
            return reuse;
        }
        self.cold_ready_rules_epoch().is_some()
    }
    fn supports_same_job_saved_image_reuse(&self) -> bool {
        #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
        if let Some(reuse) = self.saved_image_reuse_for_test {
            return reuse;
        }
        // The owning UI codec, code-owned registry and logical authoring build
        // are immutable for this adapter. A formal source opening has already
        // initialized shared empty font control state; validation adds no faces
        // or hidden author state. Core keeps exact Full-ancestor eligibility,
        // fresh physical reads, current metadata/profile and permission checks.
        true
    }
    fn supports_retained_cause_validation(&self) -> bool {
        // 通用准入沿 Trait 默认 Ok；Full 仅检查缓存资格、当前 request schema 与
        // 本地 Ref 查找，不执行 reducer、不扫描完整作者正文或构造新 Root/Diff。
        // Core 仍先锁原 A 峰值；Builtin metrics 与显式 native producer 的
        // 非空 returned-allocation 合同各自独立，不能由此 validator opt-in
        // 单独授予任意旧 scalar/structure 的结算信用。
        true
    }
    fn validate_persisted_delta(
        &self,
        asset: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        crate::owning_working::validate_persisted_ui_delta(asset, schema, delta)
    }
    fn supports_byte_noop_action(&self, request: &SemanticActionRequest) -> bool {
        matches!(
            request.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        )
    }

    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        self.supports_incremental_action(request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA)
    }
    fn supports_incremental_action(&self, request: &SemanticActionRequest) -> bool {
        crate::owning_working::authoring_effect::OPERATIONS.contains(&request.operation.as_str())
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        let input = FullyValidatedOpening::decode(self, asset, bytes)?;
        crate::owning_working::UiOwningWorking::open_completed(
            input,
            self.environment.clone(),
            self.seed_open.clone(),
        )
        .map(Some)
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        if request.operation.as_str() == "behavior.graph_actions" {
            let requirements = blueprint_editor::behavior::graph_actions::source_requirements(
                request,
                descriptors,
            )?;
            if requirements != cell_project::ProjectDomainRelationCheck::Complete {
                return Err(invalid(
                    "confirmed local UI graph actions require builtin-only callable sources",
                ));
            }
        }
        let current = resource_relations::action_source_requirements(
            self,
            asset,
            bytes,
            request,
            descriptors,
        )?;
        if current != cell_project::ProjectDomainRelationCheck::Complete {
            return Ok(current);
        }
        let doc = self.decode_layout(bytes)?;
        blueprint_editor::attachment_authoring::requested_attachment_source_requirements(
            request,
            descriptors,
            &crate::behavior::UiBehaviorHost {
                asset: Some(asset),
                document: &doc,
            },
            Clone::clone,
        )
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        resource_relations::validate(self, asset, bytes, descriptors)
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let doc = self.decode_layout(bytes)?;
        let nodes = self.query_nodes(&doc);
        let mut snapshot =
            self.query_layout_document_unbounded(project, asset, revision, &doc, &nodes)?;
        for node in &mut snapshot.nodes {
            if let Ok(id) = reference_widget(&node.reference)
                && let Some(instance) = doc
                    .nodes
                    .get(&id)
                    .and_then(|n| n.resource_instance.as_ref())
            {
                node.properties.insert(
                    name("ui.resource_contract"),
                    SemanticProperty {
                        value: resource_relations::instance_contract(self, instance, descriptors)?,
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        if let Some(attachment) = doc.attachment.as_ref().filter(|a| {
            matches!(
                a.source,
                blueprint_definition::BehaviorSource::Shared { .. }
            )
        }) {
            let resolved = blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                descriptors,
                Clone::clone,
            )?;
            let blueprint_definition::BehaviorSource::Shared { resource, .. } = &attachment.source
            else {
                unreachable!()
            };
            let (source_revision, source_hash) = if let Some(pin) = resource.pinned_revision {
                (
                    None,
                    descriptors
                        .get(resource.asset, Some(pin))
                        .map(|d| *d.hash.as_bytes()),
                )
            } else {
                let descriptor = descriptors.get_author(resource.asset);
                (
                    descriptor.map(|d| d.document_revision),
                    descriptor.map(|d| *d.hash.as_bytes()),
                )
            };
            crate::plot_authoring::enrich_catalog(
                &mut snapshot,
                asset,
                &doc,
                &resolved.definition,
                resolved.declaration_source,
                source_revision,
                source_hash,
            )?;
            let mut attached = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
                asset.into_raw(),
                revision,
                doc.attachment.as_ref(),
                Some(
                    blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
                        document: resolved.document,
                        definition: &resolved.definition,
                    },
                ),
                &crate::behavior::UiBehaviorHost {
                    asset: Some(asset),
                    document: &nodes,
                },
            )?;
            if let Some(requirements) = &resolved.requirements {
                blueprint_editor::attachment_authoring::enrich_attachment_slot_requirements(
                    &mut attached,
                    asset.into_raw(),
                    attachment.slot_id,
                    requirements,
                );
            }
            blueprint_editor::attachment_authoring::enrich_attachment_slot_types(
                &mut attached,
                asset.into_raw(),
                attachment.slot_id,
                &resolved.definition,
            );
            blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut attached);
            snapshot.nodes.extend(attached.nodes);
            if let Some(declaration) = resolved.declaration_source {
                blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                    &mut snapshot,
                    project.into_raw(),
                    asset.into_raw(),
                    attachment,
                    &resolved.definition,
                    declaration,
                );
            }
            if let Some(root) = snapshot
                .nodes
                .iter_mut()
                .find(|n| n.reference == widget_ref(asset, doc.root))
            {
                root.properties.insert(
                    name("ui.constructor_exports"),
                    SemanticProperty {
                        value: resource_relations::exports_value(
                            project,
                            asset,
                            &resolved.definition,
                            resolved.declaration_source,
                        )?,
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        bound_ui_query_projections(&mut snapshot)?;
        snapshot.canonicalize();
        Ok(snapshot)
    }
    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
        schema.operations.extend(
            blueprint_editor::attachment_authoring::attachment_operation_schema().operations,
        );
        for operation in &mut schema.operations {
            if operation.action.operation.as_str() == "behavior.event_handler_ensure" {
                for parameter in &mut operation.action.parameters {
                    if parameter.name.as_str() == "behavior.host_event" {
                        parameter.schema.allowed = crate::behavior::UI_HOST_EVENTS
                            .iter()
                            .map(|event| SemanticValue::Text((*event).into()))
                            .collect();
                    }
                }
            }
        }
        Ok(schema)
    }
    fn supports_independent_working_read(
        &self,
        asset: AssetId,
        root: &dyn cell_project::ProjectDomainWorkingState,
    ) -> bool {
        root.as_any()
            .and_then(|r| r.downcast_ref::<crate::owning_working::UiOwningWorking>())
            .is_some_and(|r| {
                r.owning_asset() == asset
                    && root.referenced_assets().is_empty()
                    && self
                        .persistence_descriptor()
                        .is_some_and(|c| root.encoded_size_upper_bound() as u64 <= c.max_body_bytes)
            })
    }
    fn query_working_page(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        revision: u64,
        root: &dyn cell_project::ProjectDomainWorkingState,
        query: &cell_semantics::SemanticQuery,
        offset: usize,
        limit: usize,
        projection: Option<&cell_project::ProjectDomainProjection>,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<(SemanticSnapshot, usize)>, ProjectCommandError> {
        let Some(root) = root
            .as_any()
            .and_then(|r| r.downcast_ref::<crate::owning_working::UiOwningWorking>())
        else {
            return Ok(None);
        };
        root.current_query_page(
            crate::owning_working::current_query::CurrentQueryPageRequest {
                adapter: self,
                project,
                asset,
                revision,
                query,
                offset,
                limit,
                projection,
            },
            budget,
        )
    }

    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let doc = self.decode_layout(bytes)?;
        self.query_layout_document(project, asset, revision, &doc, &self.query_nodes(&doc))
    }

    fn domain(&self) -> SemanticName {
        name("cell.ui")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Custom(value) if value == "ui")
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.create_layout_document(asset)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, &Default::default());
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
            return Ok(result);
        }
        layout_adapter::apply(self, asset, bytes, revision, request)
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, descriptors);
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
            return Ok(result);
        }
        layout_adapter::apply_with_sources(self, asset, bytes, revision, request, Some(descriptors))
    }
    fn apply_action_with_context(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
        context: &cell_project::ProjectDomainActionContext<'_>,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if context.asset() != asset || !self.supports(context.asset_kind()) {
            return Err(invalid("UI action context owner or kind differs"));
        }
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, descriptors);
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if context.allocated_identity().is_none() {
            if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
                return Ok(result);
            }
        } else if request.operation.as_str() != "ui.widget_create" {
            return Err(invalid("UI allocation is only valid for widget_create"));
        }
        layout_adapter::apply_with_allocation(
            self,
            asset,
            bytes,
            revision,
            request,
            Some(descriptors),
            context.allocated_identity(),
        )
    }
    fn prepare_extraction(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        self.extract_ui_attachment(context, input, descriptors)
    }

    fn duplicate_document_with_identities(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        layout_adapter::duplicate_with_identities(self, destination, bytes, identities)
    }
    fn duplicate_document_with_sources(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        layout_adapter::duplicate_with_sources(self, destination, bytes, identities, Some(sources))
    }
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "UI package rejects auxiliary roles",
            ));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            sources,
        )
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "UI author package does not accept auxiliary blocks",
            ));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
    }

    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        resource_relations::validate(self, asset, bytes, descriptors)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(resource_relations::references(&self.decode_layout(bytes)?))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode_layout(bytes).map(|_| ())
    }
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode_layout(bytes).map(|_| ())
    }
}
pub(crate) fn bound_ui_query_projections(
    snapshot: &mut SemanticSnapshot,
) -> Result<(), ProjectCommandError> {
    for node in &mut snapshot.nodes {
        for (key, property) in &mut node.properties {
            if matches!(
                key.as_str(),
                "ui.resource_contract" | "ui.constructor_exports"
            ) {
                // These are operational contracts consumed by the constructor
                // form, not presentation caches. Never turn a valid ABI into
                // an apparently empty interface. Project still bounds each
                // complete response (including schema/node overhead).
                if serde_json::to_vec(&property.value)
                    .map_err(adapter_error)?
                    .len()
                    > cell_project::DOMAIN_QUERY_MAX_BYTES
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "UI constructor contract exceeds the domain query byte budget",
                    ));
                }
            } else if matches!(
                key.as_str(),
                "behavior.attachment_record" | "ui.attachment" | "ui.resource_instance"
            ) {
                let size = serde_json::to_vec(&property.value)
                    .map_err(adapter_error)?
                    .len();
                if size > 16 * 1024 {
                    property.value = SemanticValue::Object(BTreeMap::from([
                        (name("ui.omitted"), SemanticValue::Bool(true)),
                        (name("ui.bytes"), SemanticValue::Integer(size as i64)),
                    ]));
                    property.mutable = false;
                }
            }
        }
    }
    Ok(())
}

fn target_widget(request: &SemanticActionRequest) -> Result<NodeId, ProjectCommandError> {
    reference_widget(&request.target)
}

pub(crate) fn reference_widget(reference: &SemanticRef) -> Result<NodeId, ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Err(invalid("UI target must use a document path"));
    };
    path.as_str()
        .strip_prefix("ui/widget/")
        .ok_or_else(|| invalid("target is not a UI widget"))?
        .parse::<NodeId>()
        .map_err(|_| invalid("invalid UI widget ID"))
}

/// Complete canonical reference to an author Widget in its owning resource.
pub fn widget_ref(asset: AssetId, id: NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{}", id)).expect("UI widget path is valid"),
    )
}

fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| invalid(format!("missing argument {key}")))
}

fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    text(argument(request, key)?)
}

fn argument_integer(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<i64, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Integer(value) => Ok(*value),
        _ => Err(invalid(format!("argument {key} must be an integer"))),
    }
}

fn argument_reference<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticRef, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Reference(reference) => Ok(reference),
        _ => Err(invalid(format!("argument {key} must be a reference"))),
    }
}

fn text(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid("value must be text")),
    }
}

fn boolean(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid("value must be boolean")),
    }
}

fn property(name_value: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    (
        name(name_value),
        SemanticProperty {
            value,
            mutable: true,
            sensitive: false,
        },
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in UI semantic name is valid")
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}

#[cfg(test)]
mod constructor_query_budget_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
    fn complete_contract_budget_errors_and_display_summary_policy_are_distinct() {
        let mut ids = SequenceIdGenerator::new(9_810_000);
        let asset = ids.generate();
        let adapter = UiProjectAdapter::new();
        let bytes = adapter.create_layout_document(asset).unwrap();
        for key in ["ui.resource_contract", "ui.constructor_exports"] {
            let mut snapshot = adapter.current_snapshot_base(asset, &bytes, 0).unwrap();
            snapshot.nodes[0].properties.insert(
                name(key),
                property(
                    key,
                    SemanticValue::Text("x".repeat(cell_project::DOMAIN_QUERY_MAX_BYTES)),
                )
                .1,
            );
            assert_eq!(
                bound_ui_query_projections(&mut snapshot).unwrap_err().code,
                ProjectErrorCode::BudgetExceeded
            );
        }
        let mut snapshot = adapter.current_snapshot_base(asset, &bytes, 0).unwrap();
        let complete = SemanticValue::Text("x".repeat(64 * 1024));
        for key in [
            "ui.resource_contract",
            "ui.constructor_exports",
            "ui.resource_instance",
            "ui.attachment",
            "behavior.attachment_record",
        ] {
            snapshot.nodes[0]
                .properties
                .insert(name(key), property(key, complete.clone()).1);
        }
        bound_ui_query_projections(&mut snapshot).unwrap();
        for key in ["ui.resource_contract", "ui.constructor_exports"] {
            assert_eq!(snapshot.nodes[0].properties[&name(key)].value, complete);
        }
        for key in [
            "ui.resource_instance",
            "ui.attachment",
            "behavior.attachment_record",
        ] {
            let SemanticValue::Object(summary) = &snapshot.nodes[0].properties[&name(key)].value
            else {
                panic!()
            };
            assert_eq!(summary[&name("ui.omitted")], SemanticValue::Bool(true));
        }
    }
}
