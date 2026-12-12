//! 节点尺寸调整、动作准备与 `ProjectDomainWorkingState` 领域工作态协议实现。

use super::*;

pub(super) fn plan_node_resize(
    asset: AssetId,
    request: &SemanticActionRequest,
    image: NodeImage,
    axis: usize,
) -> Result<Option<(NodeDelta, f32, f32)>, ProjectCommandError> {
    let mut layout = image
        .presentation
        .clone()
        .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
    let old_dimension = layout.size[axis];
    let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
    if !crate::project_adapter::resize_node(&mut layout.size, axis, value)? {
        return Ok(None);
    }
    let new_dimension = layout.size[axis];
    let delta = NodeDelta {
        schema_version: 1,
        asset,
        target: request.target.clone(),
        edit: FieldDelta::Presentation {
            before: image.presentation,
            after: Some(layout),
        },
    };
    Ok(Some((delta, old_dimension, new_dimension)))
}

impl Working {
    pub(super) fn prepare_resize(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        property: &str,
        axis: usize,
        image: NodeImage,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<ProjectDomainDeltaResult, ProjectCommandError> {
        let Some((delta, old_dimension, new_dimension)) =
            plan_node_resize(asset, request, image, axis)?
        else {
            return Ok(ProjectDomainDeltaResult {
                delta: serde_json::json!({
                    "property_noop": { "revision": revision, "request": request }
                }),
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            });
        };
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision exhausted"))?;
        let next = self.apply(&delta, false)?;
        let FieldDelta::Presentation { before, after } = &delta.edit else {
            unreachable!("node resize produces a presentation delta");
        };
        let appearance_value = |layout: &Option<NodePresentation>| {
            SemanticValue::Text(serde_json::to_string(layout).expect("typed node presentation"))
        };
        let old_appearance = appearance_value(before);
        let new_appearance = appearance_value(after);
        let property_change = |property, before, after| SemanticChange::PropertyChanged {
            target: request.target.clone(),
            property: name(property),
            before: Some(before),
            after: Some(after),
        };
        let diff = |old_dimension, new_dimension, old_appearance, new_appearance| SemanticDiff {
            changes: vec![
                property_change(
                    property,
                    SemanticValue::Number(f64::from(old_dimension)),
                    SemanticValue::Number(f64::from(new_dimension)),
                ),
                property_change("behavior.node_presentation", old_appearance, new_appearance),
            ],
        };
        let diff_forward = diff(
            old_dimension,
            new_dimension,
            old_appearance.clone(),
            new_appearance.clone(),
        );
        let diff_reverse = diff(new_dimension, old_dimension, new_appearance, old_appearance);
        if json_len(&diff_forward) + json_len(&diff_reverse) > MAX_DIFF_BYTES {
            return Err(invalid("node resize diff budget exceeded"));
        }
        capture_definition_candidate(candidate, next);
        Ok(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff: diff_forward,
            reverse_diff: diff_reverse,
        })
    }

    /// Apply the selected property through the ordinary author reducer. This
    /// projects one field without snapshots or reopening the graph.
    pub(super) fn project_scalar_edit(
        &self,
        asset: AssetId,
        request: &SemanticActionRequest,
        before: &NodeImage,
        target: GraphTarget,
        id: NodeId,
        property: Option<&str>,
        mut editor: BlueprintEditor,
    ) -> Result<(BlueprintEditor, NodeDelta), ProjectCommandError> {
        let registry = &self.base.registry;
        if let Some(
            property @ ("blueprint.library_input"
            | "blueprint.library_parameter"
            | "blueprint.library_context"),
        ) = property
        {
            let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
            if property == "blueprint.library_context" {
                crate::function_library::apply_context_with_bindings(
                    self.schema_source(),
                    &mut editor.node_mut(id).expect("indexed node").property,
                    value,
                    |id| self.current_binding_kind(id),
                )?;
            } else {
                crate::function_library::apply_override(
                    self.schema_source(),
                    &mut editor.node_mut(id).expect("indexed node").property,
                    property,
                    value,
                )?;
            }
        } else {
            editor = crate::project_adapter::apply_semantic_request_to_owned_candidate(
                editor,
                registry,
                asset.into_raw(),
                target,
                request,
            )?;
        }
        let edited = editor.node(id).expect("scalar reducer retains node");
        self.validate_library_context(&edited.property)?;
        let edit = match property {
            Some("blueprint.title") => FieldDelta::Title {
                before: before.node.title.clone(),
                after: edited.title.clone(),
            },
            Some("blueprint.enabled") => FieldDelta::Enabled {
                before: before.node.enabled,
                after: edited.enabled,
            },
            Some(_) => FieldDelta::Property {
                before: before.node.property.clone(),
                after: edited.property.clone(),
            },
            None => FieldDelta::Presentation {
                before: before.presentation.clone(),
                after: Some(NodePresentation {
                    position: [edited.position.x, edited.position.y],
                    size: [edited.size.x, edited.size.y],
                }),
            },
        };
        let delta = NodeDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            edit,
        };
        Ok((editor, delta))
    }
    pub(super) fn prepare_topology_with_birth_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&crate::property_pin_birth::PropertyPinBirth>,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.operation.as_str() == "blueprint.property_set" {
            self.prepare_pin_shape_capture(asset, revision, request, birth, candidate)
        } else {
            self.prepare_topology(asset, revision, request)
        }
    }
    pub(super) fn prepare_action_with_birth(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&crate::property_pin_birth::PropertyPinBirth>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_action_with_birth_capture(asset, revision, request, birth, None)
    }
    pub(super) fn prepare_action_with_birth_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&crate::property_pin_birth::PropertyPinBirth>,
        mut candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if matches!(
            request.operation.as_str(),
            "blueprint.node_create" | "blueprint.library_call_create"
        ) {
            if !self.indexed_definition() {
                return Ok(None);
            }
            return Err(invalid(
                "node_create requires the original Project command preparation context",
            ));
        }
        if self.indexed_definition()
            && matches!(
                request.operation.as_str(),
                "blueprint.pin_connect" | "blueprint.pin_disconnect"
            )
        {
            return self.prepare_wire_patch_capture(asset, revision, request, candidate);
        }
        if self.indexed_definition()
            && matches!(
                request.operation.as_str(),
                "blueprint.node_delete" | "blueprint.nodes_delete"
            )
        {
            return self.prepare_node_delete_capture(asset, revision, request, candidate);
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.node_delete"
                | "blueprint.nodes_delete"
                | "blueprint.pin_connect"
                | "blueprint.pin_disconnect"
        ) {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        if request.operation.as_str() == "blueprint.organize" {
            return self.prepare_organization(asset, revision, request, candidate);
        }
        if request.operation.as_str() == "blueprint.library_error_mode" {
            if self.indexed_definition() {
                return self.prepare_pin_shape_capture(asset, revision, request, birth, candidate);
            }
            return self.prepare_error_mode(asset, revision, request);
        }
        if let Some(proof) = self.prepare_override_noop(asset, revision, request)? {
            return Ok(Some(proof));
        }
        if let Some(proof) = self.prepare_context_noop(asset, revision, request)? {
            return Ok(Some(proof));
        }

        if matches!(
            request.operation.as_str(),
            "behavior.variable_set" | "behavior.interface_set"
        ) {
            return self.prepare_member_capture(asset, revision, request, candidate);
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.node_move" | "blueprint.nodes_move"
        ) {
            return self
                .prepare_moves_with_noop_capture(asset, revision, request, candidate)
                .map(|(r, _)| Some(r));
        }
        if !matches!(
            request.operation.as_str(),
            "blueprint.property_set" | "blueprint.node_move"
        ) {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "incremental author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("incremental action owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let (_, target, id) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete node target required"))?;
        let property = if request.operation.as_str() == "blueprint.property_set" {
            let SemanticValue::Text(property) =
                crate::project_adapter::argument(request, "blueprint.property_name")?
            else {
                return Err(invalid("property name must be text"));
            };
            if let Some(axis) = crate::project_adapter::node_dimension(property) {
                return self
                    .prepare_resize(asset, revision, request, property, axis, before, candidate)
                    .map(Some);
            }
            if matches!(before.node.property, NodeProperty::PrintString(_))
                && !self.indexed_definition()
                && !matches!(property.as_str(), "blueprint.title" | "blueprint.enabled")
            {
                return Ok(None);
            }
            if !matches!(
                property.as_str(),
                "blueprint.title"
                    | "blueprint.enabled"
                    | "blueprint.value"
                    | "blueprint.library_input"
                    | "blueprint.library_parameter"
                    | "blueprint.library_context"
                    | "blueprint.print_to_screen"
                    | "blueprint.print_to_log"
                    | "blueprint.duration"
                    | "blueprint.text_color"
                    | "blueprint.key"
                    | "blueprint.text"
            ) || (property == "blueprint.value"
                && (!fixed_property(&before.node.property)
                    || before.node.template.requires_definition_context()))
            {
                return self.prepare_topology_with_birth_capture(
                    asset, revision, request, birth, candidate,
                );
            }
            Some(property.as_str())
        } else {
            None
        };
        if matches!(property, Some("blueprint.title" | "blueprint.enabled"))
            && self.indexed_definition()
        {
            if let Some(result) = self.prepare_common_field_capture(
                asset,
                revision,
                request,
                candidate.as_deref_mut(),
            )? {
                return Ok(Some(result));
            }
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        // Large touched nodes use the full adapter rather than unbounded scalar receipts.
        if json_len(&before.node) > MAX_DELTA_BYTES / 4 {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        let registry = &self.base.registry;
        let editor = self.editor(&before);
        let old_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            revision,
            &editor,
            registry,
        )
        .author_node_family_snapshot(self.schema_source(), &before.node)
        .expect("indexed author node");
        let (editor, delta) =
            self.project_scalar_edit(asset, request, &before, target, id, property, editor)?;
        let edited = editor.node(id).expect("projected scalar node");
        if json_len(&delta) > MAX_DELTA_BYTES {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        // Prepare validates the exact reversible payload before any Project mutation.
        let applied = self.apply(&delta, false)?;
        let (_, after_image) = applied.image(&request.target)?;
        let (field, old, new) = match &delta.edit {
            FieldDelta::Title { before, after } => {
                ("behavior.node_title", json(before)?, json(after)?)
            }
            FieldDelta::Enabled { before, after } => {
                ("behavior.node_enabled", json(before)?, json(after)?)
            }
            FieldDelta::Property { before, after } => {
                ("behavior.node_property", json(before)?, json(after)?)
            }
            FieldDelta::LibraryErrorMode { .. } => {
                unreachable!("mode has its own complete receipt")
            }
            FieldDelta::Presentation { before, after } => {
                ("behavior.node_presentation", json(before)?, json(after)?)
            }
        };
        let unchanged = exact_json_eq(&old, &new);
        let property_noop = unchanged
            && self.indexed_definition()
            && request.operation.as_str() == "blueprint.property_set"
            && !crate::function_library::is_override_request(request)
            && !crate::function_library::is_context_request(request)
            && exact_json_eq(before.node.as_ref(), &crate::NodeData::from(edited));
        // An exact no-op needs no successor revision. The full reducer and identity
        // checks above still run at the revision ceiling; actual edits must advance.
        let next_revision = if property_noop {
            revision
        } else {
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("author revision exhausted"))?
        };
        let new_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            next_revision,
            &editor,
            registry,
        )
        .author_node_family_snapshot(self.schema_source(), &after_image.node)
        .expect("scalar reducer retains author node");
        let mut diff = cell_semantics::diff_complete_snapshots(&old_snapshot, &new_snapshot)
            .map_err(|error| invalid(error.to_string()))?;
        let mut reverse_diff =
            cell_semantics::diff_complete_snapshots(&new_snapshot, &old_snapshot)
                .map_err(|error| invalid(error.to_string()))?;
        if !unchanged {
            let change = |before, after| SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name(field),
                before: Some(SemanticValue::Text(
                    serde_json::to_string(&before).expect("typed field"),
                )),
                after: Some(SemanticValue::Text(
                    serde_json::to_string(&after).expect("typed field"),
                )),
            };
            diff.changes.insert(0, change(old.clone(), new.clone()));
            reverse_diff.changes.insert(0, change(new, old));
        }
        if json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        if property_noop {
            if !diff.changes.is_empty() || !reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged property has nonempty semantic diff"));
            }
            // This transient proof is bound to the request and author revision.
            // It is re-executed by is_noop_action and never enters history.
            let proof = serde_json::json!({"property_noop": {
                "revision": revision, "request": request, "delta": delta,
            }});
            if json_len(&proof) > MAX_DELTA_BYTES {
                return self.prepare_topology_with_birth_capture(
                    asset, revision, request, birth, candidate,
                );
            }
            return Ok(Some(ProjectDomainDeltaResult {
                delta: proof,
                diff,
                reverse_diff,
            }));
        }
        capture_definition_candidate(candidate, applied);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}

impl Working {
    pub(super) fn transition_record(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.get("definition_declarations").is_some() {
            return self.transition_program_declaration_batch(delta, reverse);
        }
        if delta.get("property_noop").is_some() || delta.get("wire_noop").is_some() {
            return Err(invalid("no-op proof cannot be replayed"));
        }
        if delta.get("node_delete").is_some() {
            let delta = node_delete::decode(self.base.asset, delta)?;
            return self.apply_node_delete(&delta, reverse);
        }
        if delta.get("pin_shape").is_some() {
            let delta = pin_shape::decode(self.base.asset, delta, true)?;
            return self.apply_pin_shape(&delta, reverse);
        }
        if delta.get("property_topology").is_some() {
            return Err(invalid("PropertyTopology is not a current Program delta"));
        }
        if delta.get("wire_patch").is_some() {
            if !self.indexed_definition() {
                return Err(invalid(
                    "standalone wire variant is unavailable for embedded/Library",
                ));
            }
            let wire = wire_patch::decode_for_transition(self.base.asset, delta)?;
            return self.apply_wire_patch(&wire, reverse);
        }
        if delta.get("node_insert").is_some() {
            node_insert::validate_persisted(self.base.asset, delta)?;
            let insert =
                serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
            return self.apply_node_insert(&insert, reverse);
        }
        if delta.get("member").is_some() {
            if json_len(delta) > MAX_DELTA_BYTES {
                return Err(invalid("member delta exceeds budget"));
            }
            let member = serde_json::from_value(delta.clone())
                .map_err(|error| invalid(error.to_string()))?;
            return self.apply_member(&member, reverse);
        }
        if delta.get("moves").is_some() {
            if json_len(delta) > MAX_MOVE_DELTA_BYTES {
                return Err(invalid("move batch exceeds budget"));
            }
            let batch = serde_json::from_value(delta.clone())
                .map_err(|error| invalid(error.to_string()))?;
            return self.apply_moves(&batch, reverse);
        }
        if json_len(delta) > MAX_DELTA_BYTES {
            return Err(invalid("incremental delta exceeds budget"));
        }
        let delta =
            serde_json::from_value(delta.clone()).map_err(|error| invalid(error.to_string()))?;
        self.apply(&delta, reverse)
    }
}

impl Working {
    pub(super) fn prepare_with_context_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if matches!(
            request.operation.as_str(),
            INPUT_EVENT_CREATE_ACTION
                | "blueprint.key_event_create"
                | "blueprint.key_event_set_input"
                | KEY_EVENT_SET_MODIFIERS_ACTION
        ) {
            return self
                .prepare_program_input_event(asset, revision, request, context, candidate)
                .map(Some);
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.node_create" | "blueprint.library_call_create"
        ) && self.indexed_definition()
        {
            let context = context.ok_or_else(|| {
                invalid("node_create requires the original Project command preparation context")
            })?;
            return self.prepare_node_insert_capture(
                asset,
                revision,
                request,
                context,
                candidate,
                behavior::behavior_operation_schema_ref(),
            );
        }
        if self.indexed_definition()
            && matches!(
                request.operation.as_str(),
                "blueprint.property_set" | "blueprint.library_error_mode"
            )
        {
            let birth = context
                .map(|context| {
                    crate::property_pin_birth::PropertyPinBirth::from_context(asset, context)
                })
                .transpose()?;
            return self.prepare_action_with_birth_capture(
                asset,
                revision,
                request,
                birth.as_ref(),
                candidate,
            );
        }
        self.prepare_action_with_birth_capture(asset, revision, request, None, candidate)
    }
}

impl ProjectDomainWorkingState for Working {
    fn recover_reanchored_identities(&self) -> bool {
        // Program JSON contains live members only. The typed root also owns
        // retired identities, ordered slots and accepted insertion proofs.
        self.schema == PROGRAM_SCHEMA && self.indexed_definition()
    }
    fn requires_transition_budget(&self) -> bool {
        matches!(self.base.document, Document::Program(_))
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        self.requires_transition_budget()
            .then_some(self.retained_native)
    }
    fn transition_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        self.transition_budget_upper_bound(delta, reverse, encoded_delta_bytes)
            .map(|upper| upper.map(|upper| upper.peak))
    }
    fn transition_budget_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTransitionUpperBound>, ProjectCommandError> {
        if !self.requires_transition_budget() {
            return Ok(None);
        }
        Ok(Some(node_budget::transition_upper(
            self,
            delta,
            encoded_delta_bytes,
            reverse,
        )?))
    }
    fn schema(&self) -> &str {
        self.schema
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    /// Read-only component access is borrowed from this exact immutable root.
    /// Lease authorization, root identity and budgets remain at the Project port.
    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        (schema == self.schema()).then_some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        // Any changed node makes is_original() false, so encode() must use the
        // current canonical projection. In particular a cold source containing
        // an inserted node must not retain its longer byte credit after Undo.
        // Empty dirty roots can still emit original valid noncanonical bytes;
        // retain that separate bound without scanning the author collections.
        if self.changed_nodes.is_empty() {
            self.encoded_upper_bound.max(self.base.original.len())
        } else {
            self.encoded_upper_bound
        }
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.base.references
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if matches!(
            request.operation.as_str(),
            "blueprint.key_event_set_input" | KEY_EVENT_SET_MODIFIERS_ACTION
        ) {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            let verified =
                self.prepare_program_input_event(asset, revision, request, None, None)?;
            return Ok(verified.diff.changes.is_empty()
                && verified.reverse_diff.changes.is_empty()
                && exact_json_eq(&verified.delta, &prepared.delta));
        }
        if request.operation.as_str() == "blueprint.property_set"
            && (self.indexed_definition()
                || crate::project_adapter::argument_text(request, "blueprint.property_name")
                    .is_ok_and(|property| {
                        crate::project_adapter::node_dimension(property).is_some()
                    }))
            && !crate::function_library::is_override_request(request)
            && !crate::function_library::is_context_request(request)
        {
            if !prepared.diff.changes.is_empty()
                || !prepared.reverse_diff.changes.is_empty()
                || prepared.delta.get("property_noop").is_none()
            {
                return Ok(false);
            }
            return Ok(self
                .prepare_action(asset, revision, request)?
                .is_some_and(|verified| {
                    verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && exact_json_eq(&verified.delta, &prepared.delta)
                }));
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.pin_connect" | "blueprint.pin_disconnect"
        ) {
            if !prepared.diff.changes.is_empty()
                || !prepared.reverse_diff.changes.is_empty()
                || prepared.delta.get("wire_noop").is_none()
            {
                return Ok(false);
            }
            let verified = if self.indexed_definition() {
                self.prepare_wire_patch(asset, revision, request)?
            } else {
                self.prepare_topology(asset, revision, request)?
            };
            let Some(verified) = verified else {
                return Ok(false);
            };
            return Ok(verified.delta.get("wire_noop").is_some()
                && verified.diff.changes.is_empty()
                && verified.reverse_diff.changes.is_empty()
                && exact_json_eq(&verified.delta, &prepared.delta));
        }
        if request.operation.as_str() == "blueprint.nodes_move" {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            // The move parser below bounds both lists before traversing them;
            // admit exactly its two named arguments rather than serializing an
            // arbitrary caller-supplied argument tree to validate this proof.
            if request.arguments.len() != 2
                || !request.arguments.contains_key(&name("blueprint.nodes"))
                || !request.arguments.contains_key(&name("blueprint.positions"))
            {
                return Err(invalid("move no-op arguments differ"));
            }
            let (verified, unchanged) = self.prepare_moves_with_noop(asset, revision, request)?;
            // Equality first bounds the compared JSON to the freshly prepared
            // shape/fields. Exact wire equality then distinguishes signed zero;
            // numeric Value equality or an empty Diff alone is insufficient.
            return Ok(unchanged
                && verified.diff.changes.is_empty()
                && verified.reverse_diff.changes.is_empty()
                && exact_json_eq(&verified.delta, &prepared.delta));
        }
        if crate::function_library::is_override_request(request) {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            return Ok(self
                .prepare_override_noop(asset, revision, request)?
                .is_some_and(|verified| {
                    verified.delta == prepared.delta
                        && verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && verified.delta.get("library_override_noop").is_some()
                }));
        }
        if crate::function_library::is_context_request(request) {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            return Ok(self
                .prepare_context_noop(asset, revision, request)?
                .is_some_and(|verified| {
                    verified.delta == prepared.delta
                        && verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && verified.delta.get("library_context_noop").is_some()
                }));
        }
        if request.operation.as_str() != "blueprint.library_error_mode"
            || !prepared.diff.changes.is_empty()
            || !prepared.reverse_diff.changes.is_empty()
        {
            return Ok(false);
        }
        if self.indexed_definition() {
            // A real pin-shape change needs a Project birth context. Never
            // replay it as a no-op merely because both diffs were stripped.
            if prepared.delta.get("property_noop").is_none() {
                return Ok(false);
            }
            return Ok(self
                .prepare_pin_shape(asset, revision, request, None)?
                .is_some_and(|verified| {
                    verified.delta.get("property_noop").is_some()
                        && verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && exact_json_eq(&verified.delta, &prepared.delta)
                }));
        }
        // Re-run the same bounded author reducer against this immutable state.
        // Empty presentation Diff alone cannot establish that authorship is
        // unchanged: the exact node, Pin inventory and appearance must agree.
        let Some(verified) = self.prepare_error_mode(asset, revision, request)? else {
            return Ok(false);
        };
        if prepared.delta != verified.delta
            || !verified.diff.changes.is_empty()
            || !verified.reverse_diff.changes.is_empty()
        {
            return Ok(false);
        }
        Ok(verified.delta.get("library_error_mode_noop").is_some())
    }
    fn prepare_action_with_context(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_with_context_capture(asset, revision, request, context, None)
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_action_with_birth(asset, revision, request, None)
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if self.indexed_definition()
            && matches!(
                delta.get("topology").and_then(serde_json::Value::as_str),
                Some("pin_connect" | "pin_disconnect" | "nodes_delete")
            )
        {
            return Err(invalid("standalone topology wire variant is not current"));
        }
        if delta.get("topology").is_some() {
            topology::validate_persisted(self.base.asset, delta)?;
            let delta =
                serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
            return self.apply_topology(&delta, reverse);
        }
        Ok(Arc::new(self.transition_record(delta, reverse)?))
    }
    fn encode(&self) -> Vec<u8> {
        if self.is_original() {
            return self.base.original.as_vec().clone();
        }
        count_encode();
        if matches!(self.base.document, Document::Definition(_)) && self.headers.is_some() {
            return serde_json::to_vec_pretty(&self.materialize_definition())
                .expect("validated current Definition");
        }
        self.base.document.with_definition(|definition| {
            self.write_current_members(definition);
            self.apply_node_images(definition);
        })
    }
}
