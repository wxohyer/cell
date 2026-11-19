//! Indexed inline Definition component. The owning Project domain retains the
//! slot, resource requirements, host validation, permission checks and receipts.
//! Component quotes cover the Definition part of an operation only.
use super::*;
use cell_project::{
    ProjectDomainPreparationBudget, ProjectDomainPrepareContext, ProjectDomainTransitionUpperBound,
    ProjectDomainTypedActionUpperBound, ProjectDomainWorkingStateOpenUpperBound,
};

#[derive(Default)]
pub struct BlueprintDefinitionEnvironment {
    slot: node_budget::domain_environment::EnvironmentSlot,
}
impl BlueprintDefinitionEnvironment {
    pub fn prepare(
        &self,
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        self.slot.prepare(budget, |budget| {
            crate::schema_environment::prepare(budget)?;
            crate::schema_environment::require(
                crate::action_schema_source::ActionSchemaFlavor::Behavior,
            )
        })?;
        self.slot.borrowed()?.prepare_query_actions(budget)
    }

    /// Same live immutable environment lease. This test grants no access to
    /// the component and cannot authenticate a cold source or a different root.
    pub fn owns(&self, root: &BlueprintWorkingDefinition) -> bool {
        self.slot.require().is_ok_and(|env| {
            root.state
                .base
                .environment
                .as_ref()
                .is_some_and(|installed| root.indexed_inline() && Arc::ptr_eq(installed, &env))
        })
    }
    pub fn semantic_registry(&self) -> Result<&BlueprintNodeRegistry, ProjectCommandError> {
        Ok(self.slot.borrowed()?.registry())
    }
    pub fn host_owner_affordance_metrics(
        &self,
        attached: bool,
    ) -> Result<
        (
            ProjectDomainTypedActionUpperBound,
            BlueprintDefinitionWitnessShape,
        ),
        ProjectCommandError,
    > {
        Ok(self.slot.borrowed()?.query_actions()?.owner(attached))
    }
    pub fn host_inventory_metrics(
        &self,
    ) -> Result<
        (
            ProjectDomainTypedActionUpperBound,
            BlueprintDefinitionWitnessShape,
        ),
        ProjectCommandError,
    > {
        self.slot.borrowed()?.host_inventory_metrics()
    }
    pub fn host_specs(&self) -> Result<&[blueprint::HostOperationSpec], ProjectCommandError> {
        Ok(self.slot.borrowed()?.catalog())
    }
    pub fn ui_validation_upper(
        &self,
        raw: &[u8],
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        node_budget::ui_validation_upper(raw, budget, self.slot.borrowed()?)
    }
    /// Scan the exact Definition bytes. In particular current node-row, host
    /// type-source and signature counters start at the Definition itself.
    pub fn opening_upper(
        &self,
        bytes: &[u8],
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        node_budget::opening_upper_for(
            bytes,
            budget,
            self.slot.require()?.as_ref(),
            node_budget::OpeningRoot::Definition,
        )
    }

    /// Open under the enclosing domain's paid opening contract. Both host and
    /// Definition validate the same source before the host installs its root.
    pub fn open(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<BlueprintWorkingDefinition, ProjectCommandError> {
        let env = self.slot.require()?;
        if bytes.len() > MAX_BODY_BYTES {
            return Err(invalid("inline Definition exceeds byte limit"));
        }
        let definition: BlueprintDefinition =
            serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
        definition
            .validate(DefinitionLimits::default())
            .map_err(|e| invalid(e.to_string()))?;
        let state = open_root(
            asset,
            bytes,
            Document::Definition(definition),
            Vec::new(),
            DEFINITION_COMPONENT_SCHEMA,
            Some(env),
            None,
        )?;
        Ok(BlueprintWorkingDefinition { state })
    }
}

fn record_action(request: &SemanticActionRequest) -> bool {
    matches!(
        request.operation.as_str(),
        "blueprint.node_create"
            | "blueprint.library_call_create"
            | "blueprint.node_delete"
            | "blueprint.nodes_delete"
            | "blueprint.property_set"
            | "blueprint.library_error_mode"
            | "blueprint.pin_connect"
            | "blueprint.pin_disconnect"
            | "blueprint.node_move"
            | "blueprint.nodes_move"
            | "behavior.variable_set"
            | "behavior.interface_set"
    )
}

fn record_variant(value: &serde_json::Value) -> bool {
    [
        "node_insert",
        "node_delete",
        "wire_patch",
        "pin_shape",
        "moves",
        "member",
        "edit",
    ]
    .iter()
    .any(|key| value.get(key).is_some())
}

/// Source-independent codec check; transition verifies exact current records
/// and the enclosing domain checks host-specific relations in each direction.
pub fn validate_definition_record_delta(
    asset: AssetId,
    delta: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if delta.get("definition_sequence").is_some() {
        return crate::behavior::graph_actions::validate_sequence(asset, delta);
    }
    if delta.get("definition_declarations").is_some() {
        return definition_declarations::decode(asset, delta).map(|_| ());
    }
    if delta.get("node_insert").is_some() {
        node_insert::validate_persisted(asset, delta)
    } else if delta.get("node_delete").is_some() {
        node_delete::validate_persisted(asset, delta)
    } else if delta.get("wire_patch").is_some() {
        wire_patch::validate_persisted(asset, delta)
    } else if delta.get("pin_shape").is_some() {
        pin_shape::validate_persisted(asset, delta)
    } else if record_variant(delta) {
        embedded::validate_persisted_blueprint_delta(asset, delta)
    } else {
        Err(invalid("unknown inline Definition delta"))
    }
}

impl BlueprintWorkingDefinition {
    pub(super) fn indexed_inline(&self) -> bool {
        self.state.schema == DEFINITION_COMPONENT_SCHEMA && self.state.indexed_definition()
    }
    fn check_record_target(&self, reference: &SemanticRef) -> Result<(), ProjectCommandError> {
        let target = parse_graph_target(reference)
            .or_else(|| parse_node_target(reference).map(|(a, g, _)| (a, g)))
            .or_else(|| parse_pin_target(reference).map(|(a, g, _, _)| (a, g)));
        if let Some((owner, GraphTarget::Definition { definition, graph })) = target {
            if owner != self.asset().into_raw()
                || definition != self.id()
                || self
                    .state
                    .headers
                    .as_ref()
                    .is_none_or(|h| h.graphs.get(&graph).is_none())
            {
                return Err(invalid(
                    "Definition target is outside its current live graph scope",
                ));
            }
        } else {
            // Scalar member deltas have no graph; their ordinary reducer
            // checks its own exact member namespace and live ID.
            declaration_target(self.asset(), reference)?;
        }
        Ok(())
    }
    /// Current contribution at the canonical attachment.source.definition
    /// location (three nesting levels, two-space indentation). Excludes key.
    pub fn attachment_encoded_upper(&self) -> Option<usize> {
        self.indexed_inline()
            .then_some(self.state.encoded_upper_bound)
    }
    pub fn retained_upper(&self) -> Option<u64> {
        self.indexed_inline().then_some(self.state.retained_native)
    }
    /// The caller has already reserved the bounded request scan.
    pub fn prepare_upper(
        &self,
        request: &SemanticActionRequest,
        encoded_request_bytes: u64,
    ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        if !self.indexed_inline() {
            return Ok(None);
        }
        if !record_action(request) {
            return self.declaration_prepare_upper(request, encoded_request_bytes);
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.node_move" | "blueprint.nodes_move"
        ) {
            return node_budget::indexed_move_prepare_upper(
                &self.state,
                request,
                encoded_request_bytes,
            )
            .map(Some);
        }
        if matches!(
            request.operation.as_str(),
            "behavior.variable_set" | "behavior.interface_set"
        ) {
            let meta = self
                .state
                .prepare_metadata_upper(request, encoded_request_bytes)?;
            let raw = self
                .prospective_record_shape(request, encoded_request_bytes)?
                .upper()?;
            return plus(raw, meta).map(Some);
        }
        let inner = node_budget::prepare_upper(&self.state, request, encoded_request_bytes)?;
        let paths = self
            .state
            .node_reference_cost(Working::possible_source_edits(request)?)?;
        plus(inner, paths).map(Some)
    }
    pub fn prepare(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !self.indexed_inline() || !record_action(request) {
            return Ok(None);
        }
        self.check_record_target(&request.target)?;
        self.state
            .prepare_action_with_context(self.asset(), revision, request, context)
    }
    pub fn is_noop(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if !self.indexed_inline() || !record_action(request) {
            return Ok(false);
        }
        self.state
            .is_noop_action(self.asset(), revision, request, prepared)
    }
    pub fn transition_upper(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        bytes: u64,
    ) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
        if !self.indexed_inline() {
            return Ok(None);
        }
        if delta.get("definition_sequence").is_some() {
            return crate::behavior::graph_actions::transition_sequence_upper(
                self, delta, reverse, bytes,
            )
            .map(Some);
        }
        if delta.get("definition_declarations").is_some() {
            return self.declaration_transition_upper(delta, reverse, bytes);
        }
        if !record_variant(delta) {
            return Ok(None);
        }
        let mut upper = if delta.get("moves").is_some() {
            node_budget::indexed_move_transition_upper(&self.state, delta, bytes)?
        } else if delta.get("member").is_some() {
            // One scalar declaration and its name index, with the same envelope
            // in either direction; no other declaration/group payload is cloned.
            let key = BlueprintDefinitionWitnessShape::from_value(delta)?;
            let q = key.upper()?;
            ProjectDomainTransitionUpperBound {
                peak: q,
                retained_resident_bytes: Some(q.resident_bytes),
            }
        } else {
            node_budget::transition_upper(&self.state, delta, bytes, reverse)?
        };
        let refresh = self.intrinsic_record_refresh_upper(delta, bytes)?;
        let refs = self.state.sparse_reference_upper(delta)?;
        upper.peak = plus(plus(upper.peak, refresh.peak)?, refs)?;
        upper.retained_resident_bytes = upper
            .retained_resident_bytes
            .zip(refresh.retained_resident_bytes)
            .map(|(a, b)| node_budget::sum(&[a, b, refs.resident_bytes]))
            .transpose()?;
        Ok(Some(upper))
    }
    /// Produce the changed immutable component only. The owning host must
    /// validate the composed candidate (including slot, Plot and public refs)
    /// before returning its accepted transition.
    pub fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.get("definition_sequence").is_some() {
            return crate::behavior::graph_actions::transition_sequence(self, delta, reverse);
        }
        if delta.get("definition_declarations").is_some() {
            return self.transition_declaration_record(delta, reverse);
        }
        if !self.indexed_inline() || !record_variant(delta) {
            return Err(invalid("expected indexed inline Definition record"));
        }
        let target = serde::Deserialize::deserialize(
            delta
                .get("graph")
                .or_else(|| delta.get("target"))
                .ok_or_else(|| invalid("Definition record target absent"))?,
        )
        .map_err(|e: serde_json::Error| invalid(e.to_string()))?;
        self.check_record_target(&target)?;
        self.finish_local_candidate(delta, self.state.transition_record(delta, reverse)?)
    }
}

impl BlueprintWorkingDefinition {
    /// The sole empty graph emitted by the host's confirmed behavior factory.
    /// Compare every live serialized collection, including optional presentation
    /// maps, without materializing the surrounding Definition or its baseline.
    pub fn matches_fresh_behavior(
        &self,
        expected: &BlueprintDefinition,
    ) -> Result<bool, ProjectCommandError> {
        let [graph] = expected.graphs.as_slice() else {
            return Ok(false);
        };
        if !self.indexed_inline()
            || expected.id != self.id()
            || expected.main_event_graph != Some(graph.id)
            || graph.name != "main"
            || !graph.locals.is_empty()
            || !graph.data.nodes.is_empty()
            || !graph.data.connections.is_empty()
            || graph.data.presentation != Default::default()
            || !expected.types.is_empty()
            || !expected.variables.is_empty()
            || !expected.events.is_empty()
            || !expected.interfaces.is_empty()
            || !expected.handlers.is_empty()
            || !expected.bindings.is_empty()
            || !expected.imports.is_empty()
            || !expected.library_imports.is_empty()
        {
            return Ok(false);
        }
        let state = &self.state;
        let base = state.base.document.definition();
        let headers = state.headers.as_ref().expect("indexed headers");
        let Some(current) = self.graph(GraphTarget::Definition {
            definition: self.id(),
            graph: graph.id,
        }) else {
            return Ok(false);
        };
        Ok(headers.graphs.len() == 1
            && current.name() == graph.name
            && current.local_count() == 0
            && state.current_members.main_event_graph() == Some(graph.id)
            && state.indexes().live_count() == 0
            && state.indexes().presentation_count(graph.id) == Some(0)
            && current.connection_count() == 0
            && state.graph_groups(graph.id).is_empty()
            && state.current_members.comments(graph.id).is_empty()
            && state.current_members.group_pins(graph.id).is_empty()
            && current.routes_iter().len() == 0
            && base.types.is_empty()
            && base.imports.is_empty()
            && headers.library_imports.is_empty()
            && state.variables.len() == 0
            && state.interfaces.len() == 0
            && headers.bindings.is_empty()
            && state.current_members.events_len() == 0
            && state.current_members.handlers_len() == 0)
    }
    pub fn graph_action_node_degree_upper(&self) -> Option<(usize, usize)> {
        Some((
            self.state.node_indexes.as_ref()?.max_node_pins,
            self.state.wires.as_ref()?.max_degree,
        ))
    }
    pub fn component_host_specs(
        &self,
    ) -> Result<&[blueprint::HostOperationSpec], ProjectCommandError> {
        self.state
            .base
            .environment
            .as_ref()
            .map(|e| e.catalog())
            .ok_or_else(|| invalid("current component host source unavailable"))
    }
    pub fn component_host_catalog_bound(
        &self,
    ) -> Result<ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        self.state
            .base
            .environment
            .as_ref()
            .ok_or_else(|| invalid("component host environment missing"))?
            .catalog_constructor_upper()
    }
    pub fn attachment_text_bytes(&self) -> Result<usize, ProjectCommandError> {
        let h = self
            .state
            .headers
            .as_ref()
            .ok_or_else(|| invalid("current Definition text source absent"))?;
        self.state
            .text_bytes
            .checked_add(h.identities.text)
            .and_then(|n| n.checked_sub(h.identities.event_host_names))
            .and_then(|n| n.checked_add(h.static_text()))
            .and_then(|n| usize::try_from(n as i128 + h.identities.import_text_growth).ok())
            .ok_or_else(|| invalid("current Definition text aggregate overflow"))
    }
    pub fn bound_library_contexts(
        &self,
        id: BindingId,
    ) -> impl Iterator<Item = (GraphId, NodeId)> + '_ {
        self.state
            .node_indexes
            .as_ref()
            .and_then(|n| n.declaration_users.as_ref())
            .and_then(|u| u.contexts(id))
            .into_iter()
            .flat_map(|n| n.iter().map(|(key, _)| *key))
    }
    pub fn event(&self, id: blueprint_definition::EventId) -> Option<&EventDeclaration> {
        self.state.current_members.event(id)
    }
    pub fn handlers_for_target(
        &self,
        binding: BindingId,
    ) -> impl Iterator<Item = &blueprint_definition::EventHandlerDeclaration> {
        self.state
            .headers
            .as_ref()
            .and_then(|h| {
                h.metadata
                    .consumers(super::definition_declarations::DeclKey::Binding(binding))
            })
            .into_iter()
            .flat_map(|set| set.iter())
            .filter_map(move |(key, _)| {
                if let super::definition_declarations::DeclKey::Handler(id) = key {
                    self.state.current_members.handler(*id)
                } else {
                    None
                }
            })
    }
}

impl BlueprintWorkingDefinition {
    /// Check the original request/context binding of a self-replaying record.
    /// The caller must run the *same* forward/inverse transition in this job.
    /// NodeInsert and PinShape reconstruct the body from the current declaration
    /// sources, check exact old payloads/anchors and validate retired membership.
    /// This verifies the cause of an existing effect; it never issues a birth.
    pub fn verifies_replayed_record_intent(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
        delta: &serde_json::Value,
    ) -> Result<bool, ProjectCommandError> {
        if !self.indexed_inline()
            || context.asset() != self.asset()
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid(
                "replayed Definition request owner/revision differs",
            ));
        }
        let (record, expected_birth) = if let Some(record) = delta.get("node_insert") {
            (
                record,
                Some(json(&node_insert::NodeCreateBirth::from_context(context))?),
            )
        } else if let Some(record) = delta.get("pin_shape") {
            let birth = if record.get("birth").is_some_and(|v| !v.is_null()) {
                Some(json(
                    &crate::property_pin_birth::PropertyPinBirth::from_context(
                        self.asset(),
                        context,
                    )?,
                )?)
            } else {
                None
            };
            (record, birth)
        } else if let Some(record) = delta.get("wire_patch").or_else(|| delta.get("node_delete")) {
            // Both reducers independently re-plan the complete closure against
            // the original source on forward and the restored source on inverse.
            (record, None)
        } else {
            return self.verifies_sparse_request(revision, request, delta);
        };
        let actual: SemanticActionRequest = serde::Deserialize::deserialize(
            record
                .get("request")
                .ok_or_else(|| invalid("replayed record request absent"))?,
        )
        .map_err(|e: serde_json::Error| invalid(e.to_string()))?;
        if !exact_json_eq(&actual, request)
            || record.get("birth").filter(|v| !v.is_null()) != expected_birth.as_ref()
        {
            return Err(invalid(
                "replayed Definition action differs from original cause",
            ));
        }
        Ok(true)
    }

    /// The forward reducer already verified meaning. Require the original
    /// producer's exact typed serialization before reusing its result as a
    /// cause. A decoder can accept alternate spellings of defaulted fields.
    pub fn verify_forward_record_encoding(
        &self,
        raw: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        fn canonical<T: serde::de::DeserializeOwned + Serialize>(
            raw: &serde_json::Value,
        ) -> Result<(), ProjectCommandError> {
            let record = T::deserialize(raw).map_err(|e| invalid(e.to_string()))?;
            // Compare the Value produced by the normal encoder, including
            // numerical representation and the sign of floating-point zero.
            if !exact_json_eq(&json(&record)?, raw) {
                return Err(invalid(
                    "forward Definition record differs from canonical encoding",
                ));
            }
            Ok(())
        }

        if raw.get("node_insert").is_some() {
            canonical::<node_insert::NodeInsert>(raw)?;
        } else if raw.get("node_delete").is_some() {
            canonical::<node_delete::LocalNodeDelete>(raw)?;
        } else if raw.get("wire_patch").is_some() {
            canonical::<wire_patch::WireDelta>(raw)?;
        } else if raw.get("pin_shape").is_some() {
            canonical::<pin_shape::PinShapeDelta>(raw)?;
        } else if raw.get("definition_declarations").is_none()
            && raw.get("member").is_none()
            && raw.get("edit").is_none()
        {
            return Err(invalid(
                "Definition record has no closed forward cause codec",
            ));
        }
        // Compound declarations and sparse member/scalar effects already
        // compare the complete producer output and raw input during replay.
        self.verify_forward_record_births(raw)
    }
}

/// An explicit, operation-local pair. The receipt and its new root come from
/// one reducer invocation on the same immutable source. It does not publish
/// author state, confer access or cross the enclosing Project prepare boundary.
pub struct PreparedDefinitionChange {
    result: ProjectDomainDeltaResult,
    next: BlueprintWorkingDefinition,
}
impl PreparedDefinitionChange {
    /// Only prepare's explicit no-op verification returns the same root Arc.
    /// A consumer may discard this transient proof, never serialize it.
    pub fn is_verified_noop(&self, source: &BlueprintWorkingDefinition) -> bool {
        self.result.diff.changes.is_empty()
            && self.result.reverse_diff.changes.is_empty()
            && Arc::ptr_eq(&self.next.state, &source.state)
    }
    pub fn into_parts(self) -> (ProjectDomainDeltaResult, BlueprintWorkingDefinition) {
        (self.result, self.next)
    }
}
pub(super) fn plus(
    a: ProjectDomainTypedActionUpperBound,
    b: ProjectDomainTypedActionUpperBound,
) -> Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    Ok(ProjectDomainTypedActionUpperBound {
        work_units: node_budget::sum(&[a.work_units, b.work_units])?,
        staged_bytes: node_budget::sum(&[a.staged_bytes, b.staged_bytes])?,
        resident_bytes: node_budget::sum(&[a.resident_bytes, b.resident_bytes])?,
    })
}
impl BlueprintWorkingDefinition {
    pub fn prepare_with_candidate_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        if !self.indexed_inline() || !record_action(r) {
            return Ok(None);
        }
        let Some(mut producer) = self.prepare_upper(r, input)? else {
            return Ok(None);
        };
        let shape = self.prospective_record_shape(r, input)?;
        let refresh = self.record_refresh_upper_for_shape(shape)?;
        // A candidate that used to die inside prepare can now overlap the
        // complete receipt. Original cumulative construction bounds cover its
        // COW paths, even for a producer that retained only Delta/Diff before.
        producer.resident_bytes = producer.resident_bytes.max(producer.staged_bytes);
        plus(
            plus(producer, refresh.peak)?,
            self.state.prepare_metadata_upper(r, input)?,
        )
        .map(Some)
    }
    pub fn prepare_with_candidate(
        &self,
        revision: u64,
        r: &SemanticActionRequest,
        context: Option<&ProjectDomainPrepareContext>,
    ) -> Result<Option<PreparedDefinitionChange>, ProjectCommandError> {
        if !self.indexed_inline() || !record_action(r) {
            return Ok(None);
        }
        self.check_record_target(&r.target)?;
        let mut captured = None;
        let Some(result) = self.state.prepare_with_context_capture(
            self.asset(),
            revision,
            r,
            context,
            Some(&mut captured),
        )?
        else {
            return Ok(None);
        };
        let next = if result.diff.changes.is_empty()
            && result.reverse_diff.changes.is_empty()
            && self
                .state
                .is_noop_action(self.asset(), revision, r, &result)?
        {
            self.clone()
        } else if let Some(state) = captured {
            self.finish_local_candidate(&result.delta, state)?
        } else {
            return Err(invalid(
                "Definition producer omitted candidate for a changed record",
            ));
        };
        Ok(Some(PreparedDefinitionChange { result, next }))
    }
    fn finish_local_candidate(
        &self,
        delta: &serde_json::Value,
        mut state: Working,
    ) -> Result<Self, ProjectCommandError> {
        state.sync_sparse_metadata(&self.state, delta)?;
        if let Some(mut shapes) = state.witness_shapes.take() {
            Arc::make_mut(&mut shapes).refresh(&state, delta)?;
            state.witness_shapes = Some(shapes);
        }
        state.refresh_retained_native()?;
        Ok(Self {
            state: Arc::new(state),
        })
    }
}

impl Working {
    // Number of node declaration-reference rows that can change in a selected
    // action. Wire, movement, title and value-only changes preserve these roots.
    fn possible_source_edits(r: &SemanticActionRequest) -> Result<usize, ProjectCommandError> {
        match r.operation.as_str() {
            "blueprint.node_create"|"blueprint.library_call_create"|"blueprint.node_delete"=>Ok(1),
            "blueprint.nodes_delete"=>r.arguments.iter().find_map(|(key,value)|if key.as_str()=="blueprint.nodes" {
                if let SemanticValue::List(items)=value{Some(items.len())}else{None}
            }else{None}).ok_or_else(||invalid("node selection missing from delete scope")),
            "blueprint.property_set"=>Ok(usize::from(r.arguments.iter().any(|(k,v)|k.as_str()=="blueprint.property_name"
                && matches!(v,SemanticValue::Text(p) if matches!(p.as_str(),"blueprint.symbol"|"blueprint.library_context"|"blueprint.receiver_event"|"blueprint.collection_body"))))),
            _=>Ok(0),
        }
    }
    fn node_reference_cost(
        &self,
        n: usize,
    ) -> Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let users = self
            .indexes()
            .declaration_users
            .as_ref()
            .ok_or_else(|| invalid("Definition node reference source absent"))?;
        let refs = n
            .checked_mul(
                self.headers
                    .as_ref()
                    .expect("indexed headers")
                    .library_imports
                    .len()
                    + 1,
            )
            .ok_or_else(|| invalid("node library reference width overflow"))?;
        let bytes = users.change_cost(refs)?;
        Ok(ProjectDomainTypedActionUpperBound {
            work_units: bytes,
            staged_bytes: bytes,
            resident_bytes: bytes,
        })
    }
    pub(super) fn sparse_reference_upper(
        &self,
        delta: &serde_json::Value,
    ) -> Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let n = if let Some(patch) = delta.get("node_delete") {
            patch["node_runs"]
                .as_array()
                .ok_or_else(|| invalid("delete node runs missing"))?
                .iter()
                .try_fold(0usize, |count, run| {
                    count
                        .checked_add(
                            run["nodes"]
                                .as_array()
                                .ok_or_else(|| invalid("delete node run missing"))?
                                .len(),
                        )
                        .ok_or_else(|| invalid("delete node count overflow"))
                })?
        } else {
            usize::from(
                delta.get("node_insert").is_some()
                    || delta.get("pin_shape").is_some()
                    || delta
                        .get("edit")
                        .and_then(|v| v.get("field"))
                        .and_then(serde_json::Value::as_str)
                        == Some("Property"),
            )
        };
        let mut upper = self.node_reference_cost(n)?;
        let mut rows = 0usize;
        let mut ports = 0usize;
        let mut bytes = 0u64;
        let mut take = |key: definition_declarations::DeclKey,
                        parameter_count: usize,
                        wire: u64|
         -> Result<(), ProjectCommandError> {
            let measured = self
                .declaration_metrics(&key)
                .map_or(wire, |(native, compact)| native.max(compact).max(wire));
            bytes = node_budget::sum(&[bytes, measured])?;
            rows = rows
                .checked_add(1)
                .ok_or_else(|| invalid("declaration quote cardinality overflow"))?;
            ports = ports
                .checked_add(parameter_count)
                .ok_or_else(|| invalid("declaration quote port overflow"))?;
            Ok(())
        };
        if let Some(p) = delta.get("node_delete") {
            for e in p["events"]
                .as_array()
                .ok_or_else(|| invalid("delete event closure missing"))?
            {
                let id = e["id"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("delete event fee identity"))?;
                let count = e["before"]["parameters"]
                    .as_array()
                    .map_or(0, Vec::len)
                    .max(e["after"]["parameters"].as_array().map_or(0, Vec::len));
                take(definition_declarations::DeclKey::Event(id), count, 0)?;
            }
            for run in p["handler_runs"]
                .as_array()
                .ok_or_else(|| invalid("delete handler closure missing"))?
            {
                for h in run["handlers"]
                    .as_array()
                    .ok_or_else(|| invalid("delete handler rows missing"))?
                {
                    let id = h["id"]
                        .as_str()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("delete handler identity"))?;
                    take(
                        definition_declarations::DeclKey::Handler(id),
                        0,
                        node_budget::native(h, true)?,
                    )?;
                }
            }
        } else if let Some(kind) = delta.get("member").and_then(serde_json::Value::as_str) {
            let path = delta["target"]["identity"]["path"]
                .as_str()
                .ok_or_else(|| invalid("member quote path absent"))?;
            let id = path.rsplit('/').next().unwrap_or_default();
            match kind {
                "variables" => take(
                    definition_declarations::DeclKey::Variable(
                        id.parse().map_err(|_| invalid("variable quote identity"))?,
                    ),
                    0,
                    0,
                )?,
                "interfaces" => {
                    let id = id
                        .parse()
                        .map_err(|_| invalid("interface quote identity"))?;
                    let row = self
                        .interfaces
                        .get(&id)
                        .ok_or_else(|| invalid("interface fee source absent"))?;
                    take(
                        definition_declarations::DeclKey::Interface(id),
                        row.inputs.len() + row.outputs.len(),
                        0,
                    )?;
                }
                _ => return Err(invalid("unknown member quote kind")),
            }
        }
        if rows != 0 {
            let (stage, retained) = self.declaration_paths_upper(rows, ports, 0, 0)?;
            // Two owned declaration projections, the before and after codec
            // comparisons, and the row+signature metric refresh.
            let payload = bytes
                .checked_mul(6)
                .ok_or_else(|| invalid("sparse metadata source cost overflow"))?;
            upper = plus(
                upper,
                ProjectDomainTypedActionUpperBound {
                    work_units: node_budget::sum(&[stage, payload])?,
                    staged_bytes: node_budget::sum(&[stage, payload])?,
                    resident_bytes: node_budget::sum(&[retained, bytes])?,
                },
            )?;
        }
        Ok(upper)
    }
}

impl BlueprintWorkingDefinition {
    /// Actual registered template record/semantic-family allocation and pin
    /// count, borrowed by a transaction-local symbolic sequence planner.
    pub fn sequence_create_profile(
        &self,
        kind: &str,
    ) -> Option<(crate::BlueprintDefinitionWitnessShape, u64, usize)> {
        self.state.base.create_profiles.sequence_profile(kind)
    }
}

impl BlueprintWorkingDefinition {
    /// Borrow only this live node's measured row and its actual adjacency/group
    /// summaries. Unrelated graphs, assets and library catalogs are not scanned.
    pub fn sequence_node_cost(
        &self,
        g: GraphId,
        n: NodeId,
    ) -> Result<(u64, crate::BlueprintDefinitionWitnessShape), ProjectCommandError> {
        use crate::{
            BlueprintDefinitionRecordKey as Key, BlueprintDefinitionWitnessShape as Shape,
        };
        let state = &self.state;
        let node = &state
            .node_tables
            .get(&g)
            .and_then(|t| t.get(&n))
            .ok_or_else(|| invalid("missing sequence node"))?
            .node;
        let record = state
            .indexes()
            .record_metrics((g, n))
            .ok_or_else(|| invalid("missing sequence node metrics"))?;
        let template = &state.base.registry.definition(node.template).kind;
        let family = state
            .base
            .create_profiles
            .sequence_profile(template.as_str())
            .map_or(0, |(_, f, _)| f);
        let mut affected = Shape::default();
        let w = state
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .ok_or_else(|| invalid("missing indexed graph wires"))?;
        for id in &node.pins {
            for index in [&w.incoming, &w.outgoing] {
                if let Some(a) = index.get(&(n, *id)) {
                    affected = affected
                        .checked_add(Shape::wire_upper().scaled(a.edges.len() as u64)?)?
                        .checked_add(Shape::routes_upper(
                            a.route_count as u64,
                            a.route_encoded_bytes as u64,
                        )?)?;
                }
            }
        }
        if let Some(refs) = state.current_members.references.node_refs((g, n)) {
            refs.try_visit_borrowed(|r, _| -> Result<(), ProjectCommandError> {
                let k = match r {
                    node_indexes::AttachmentRef::Group(id) => Key::Group(g, *id),
                    node_indexes::AttachmentRef::GroupPin(id, _) => Key::GroupPins(g, *id),
                    _ => return Ok(()),
                };
                if let Some(s) = self.record_shape(&k) {
                    affected = affected.checked_add(s)?
                }
                Ok(())
            })?;
        }
        Ok((
            node_budget::sum(&[
                family,
                record.projection.body_native as u64,
                record.projection.geometry_native as u64,
                record.projection.row_temporary as u64,
            ])?,
            affected,
        ))
    }
}

impl BlueprintWorkingDefinition {
    pub fn sequence_member_paths(
        &self,
        pins: usize,
        wires: usize,
    ) -> Result<u64, ProjectCommandError> {
        self.state
            .declaration_paths_upper(0, pins, 1, wires)
            .map(|(staged, _)| staged)
    }
    /// Cached extents only, even for a malformed/unresolved nested request.
    pub fn sequence_quote_work_upper(
        &self,
        steps: usize,
        input: u64,
    ) -> Result<u64, ProjectCommandError> {
        self.sequence_quote_work(steps, input, 0)
    }
    /// Existing-subject addresses can occur in either the original request or
    /// the authenticated effect endpoints. Input decoding/alias expansion and
    /// traversal of an already parsed raw receipt have separate work owners.
    pub fn sequence_receipt_quote_work_upper(
        &self,
        steps: usize,
        request_hint: u64,
        wire: u64,
    ) -> Result<u64, ProjectCommandError> {
        self.sequence_quote_work(steps, request_hint, wire)
    }
    fn sequence_quote_work(
        &self,
        steps: usize,
        input: u64,
        wire: u64,
    ) -> Result<u64, ProjectCommandError> {
        let (p, e) = self
            .graph_action_node_degree_upper()
            .ok_or_else(|| invalid("missing Definition degree metrics"))?;
        let h = self.state.indexes().identity_lookup_height() as u64 + 4;
        // Symbols with an explicit existing node or Pin address name at
        // least 32 bytes of persistent identity. The forecast memoizes their
        // row/adjacency summaries once per existing NodeId; alias lookups do
        // not revisit the node's entire pin inventory. Compound moves can
        // name multiple targets in one step, hence the independent wire cap.
        let slots = node_budget::sum(&[input, wire])? / 32 + steps as u64 + 1;
        let indexes = self.state.indexes();
        let subjects = (indexes.live_count() as u64).min(slots);
        let pins = (indexes.live_pin_count() as u64).min(
            subjects
                .checked_mul(p as u64)
                .ok_or_else(|| invalid("sequence source pin count overflow"))?,
        );
        let edges = (self
            .state
            .wires
            .as_ref()
            .ok_or_else(|| invalid("sequence has no wire index"))?
            .edge_count() as u64
            * 2)
        .min(
            pins.checked_mul(e as u64)
                .ok_or_else(|| invalid("sequence source edge count overflow"))?,
        );
        let reverse = self.state.current_members.references.max_node_refs() as u64;
        let rows = node_budget::sum(&[
            slots,
            pins * 2,
            edges,
            subjects
                .checked_mul(reverse)
                .ok_or_else(|| invalid("sequence reverse source overflow"))?,
        ])?;
        node_budget::sum(&[
            // Original tagged UTF-8, selected raw callable/spec parsing,
            // diagnostic and source-hash passes. A prospective quote checks
            // its library source scans against the prepaid input-derived
            // tranche BEFORE visiting them; unrelated libraries do not make
            // an ordinary sequence cost more.
            input
                .checked_mul(288)
                .ok_or_else(|| invalid("sequence input work overflow"))?,
            // Forward and inverse step heads, restored input view, and paired
            // witness each walk borrowed Value tokens (32 traversal units).
            wire.checked_mul(4 * 32)
                .ok_or_else(|| invalid("sequence receipt input work overflow"))?,
            rows.checked_mul(h * 48)
                .ok_or_else(|| invalid("sequence scope work overflow"))?,
        ])
    }
}
impl Working {
    fn prepare_metadata_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        use definition_declarations::DeclKey as K;
        let mut records = 0usize;
        let mut ports = 0usize;
        let mut payload = 0u64;
        let mut take = |key: K, n: usize| -> Result<(), ProjectCommandError> {
            let bytes = self.declaration_metrics(&key).map_or(0, |(a, b)| a.max(b));
            payload = node_budget::sum(&[payload, bytes])?;
            records = records
                .checked_add(1)
                .ok_or_else(|| invalid("metadata plan row count"))?;
            ports = ports
                .checked_add(n)
                .ok_or_else(|| invalid("metadata plan port count"))?;
            Ok(())
        };
        match r.operation.as_str() {
            "behavior.variable_set" | "behavior.interface_set" => {
                let path = match &r.target.identity {
                    cell_semantics::SemanticIdentity::DocumentPath { path, .. } => path.as_str(),
                    _ => return Err(invalid("metadata plan target missing")),
                };
                let id = path.rsplit('/').next().unwrap_or_default();
                if r.operation.as_str() == "behavior.variable_set" {
                    take(
                        K::Variable(id.parse().map_err(|_| invalid("invalid variable ID"))?),
                        0,
                    )?;
                } else {
                    let id = id.parse().map_err(|_| invalid("invalid interface ID"))?;
                    take(
                        K::Interface(id),
                        self.interfaces
                            .get(&id)
                            .map_or(0, |v| v.inputs.len() + v.outputs.len()),
                    )?;
                }
                payload = node_budget::sum(&[payload, input])?;
            }
            "blueprint.node_delete" | "blueprint.nodes_delete" => {
                let GraphTarget::Definition { graph, .. } =
                    node_delete::borrowed_request_graph(self.base.asset, r)?;
                node_delete::visit_request_targets(self.base.asset, r, |id| {
                    if let Some(refs) = self.current_members.references.node_refs((graph, id)) {
                        refs.try_visit_borrowed(|k, _| match k {
                            node_indexes::AttachmentRef::EventEntry(e) => take(
                                K::Event(*e),
                                self.current_members
                                    .event(*e)
                                    .map_or(0, |v| v.parameters.len()),
                            ),
                            node_indexes::AttachmentRef::Handler(h) => take(K::Handler(*h), 0),
                            _ => Ok(()),
                        })?;
                    }
                    Ok(())
                })?;
            }
            _ => {}
        }
        if records == 0 {
            return Ok(ProjectDomainTypedActionUpperBound {
                work_units: 0,
                staged_bytes: 0,
                resident_bytes: 0,
            });
        }
        let (stage, retained) = self.declaration_paths_upper(records, ports, 0, 0)?;
        let bytes = payload
            .checked_mul(6)
            .ok_or_else(|| invalid("metadata plan payload overflow"))?;
        Ok(ProjectDomainTypedActionUpperBound {
            work_units: node_budget::sum(&[stage, bytes])?,
            staged_bytes: node_budget::sum(&[stage, bytes])?,
            resident_bytes: node_budget::sum(&[retained, payload])?,
        })
    }
}

impl BlueprintWorkingDefinition {
    pub fn sequence_symbolic_signature(
        &self,
        graph: GraphId,
        template: NodeTemplate,
        property: &NodeProperty,
        format_args: usize,
    ) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
        let lookup = signature_metrics::CurrentEntryLookup::prospective(&self.state, graph)?;
        let cache = self
            .state
            .signature_metrics
            .as_ref()
            .ok_or_else(|| invalid("prospective schema source absent"))?;
        let recipe = blueprint_definition::newborn_pin_layout_recipe(
            &lookup,
            graph,
            template,
            property,
            format_args,
            cache.host_lease().as_ref(),
        )
        .map_err(|e| invalid(e.to_string()))?;
        lookup
            .measured_recipe(&recipe)
            .map_err(|e| invalid(e.to_string()))
    }
}

impl BlueprintWorkingDefinition {
    pub fn sequence_template(&self, kind: &str) -> Option<NodeTemplate> {
        self.state
            .base
            .registry
            .find_kind(&kind.parse().ok()?)
            .map(|d| d.template)
    }
}
impl BlueprintWorkingDefinition {
    /// Serialized dynamic PinDefinition + persistent PinId inventory and the
    /// semantic Pin family. All dimensions originate at the actual producer's
    /// immutable schema and resolved signature, without instantiating a node.
    pub fn sequence_pin_fields_upper(
        &self,
        shape: blueprint_definition::SignatureShape,
    ) -> Result<(BlueprintDefinitionWitnessShape, u64), ProjectCommandError> {
        let env = self
            .state
            .base
            .environment
            .as_ref()
            .ok_or_else(|| invalid("pin schema source absent"))?;
        let raw = env
            .pin_definition_schema()
            .raw_shape_upper(shape.pins, shape.id_bytes, shape.label_bytes)
            .map_err(invalid)?;
        let (n, p, width) = node_budget::symbolic_pin_reference_metrics(&self.state)?;
        let pins = env
            .pin_schema()
            .signature_direction_upper(
                shape.pins,
                shape.inputs,
                shape.outputs,
                shape.id_bytes,
                node_budget::sum(&[shape.label_bytes, shape.id_bytes])?,
                n,
                p,
                width,
            )
            .map_err(invalid)?;
        let uuids = shape
            .pins
            .checked_mul(64)
            .ok_or_else(|| invalid("signature PinId byte upper overflow"))?;
        let raw_bytes = node_budget::sum(&[
            raw.decoded_string_bytes
                .checked_mul(6)
                .ok_or_else(|| invalid("signature escaped text width"))?,
            raw.values
                .checked_add(raw.entries)
                .and_then(|n| n.checked_mul(32))
                .ok_or_else(|| invalid("signature scalar wire width"))?,
            uuids,
            64,
        ])?;
        Ok((
            BlueprintDefinitionWitnessShape {
                records: 0,
                objects: raw.containers,
                fields: raw.entries,
                arrays: node_budget::sum(&[raw.containers, 2])?,
                items: node_budget::sum(&[raw.items, shape.pins, shape.pins])?,
                strings: node_budget::sum(&[raw.strings, raw.entries, shape.pins])?,
                compact_bytes: raw_bytes,
            },
            pins.native_bytes,
        ))
    }
}
impl BlueprintDefinitionEnvironment {
    /// Reachable immutable source retained by this live adapter's prepared slot.
    pub fn retained_upper(&self) -> Option<u64> {
        self.slot.borrowed().ok()?.retained_upper().ok()
    }
    /// Freshly opened objects share their exact prepared environment with the
    /// enclosing root. Return only the residual of this component's own raw
    /// open quote. Peak work, transient allocation and full root size do not
    /// change. The caller composes this only with that same live environment.
    pub fn new_component_retained_upper(
        &self,
        open: ProjectDomainWorkingStateOpenUpperBound,
    ) -> Result<u64, ProjectCommandError> {
        open.resident_bytes
            .checked_sub(self.slot.borrowed()?.retained_upper()?)
            .ok_or_else(|| invalid("component open upper does not cover current environment"))
    }
}
