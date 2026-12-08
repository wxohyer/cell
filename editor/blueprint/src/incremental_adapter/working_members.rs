//! 定义成员（变量/接口/函数等）增量变更与覆写无操作准备逻辑。

use super::*;

impl Working {
    pub(super) fn apply_member(
        &self,
        delta: &MemberDelta,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.schema_version != 1
            || delta.asset != self.base.asset
            || json_len(delta) > MAX_DELTA_BYTES
        {
            return Err(invalid("member delta identity or budget differs"));
        }
        let (before, after) = if reverse {
            (&delta.after, &delta.before)
        } else {
            (&delta.before, &delta.after)
        };
        let mut state = self.clone();
        state.collection_edit_stats = CollectionEditStats::default();
        let (old_size, new_size) = match (delta.member.as_str(), before, after) {
            (
                "variables",
                MemberFields::Variable {
                    name: before_name,
                    data_type: before_type,
                    default: before_default,
                },
                MemberFields::Variable {
                    name: after_name,
                    data_type: after_type,
                    default: after_default,
                },
            ) => {
                if before_type != after_type || before_default.is_some() != after_default.is_some()
                {
                    return Err(invalid("member delta cannot change type or default shape"));
                }
                let (id, variable) = self.variable_from_ref(&delta.target)?;
                if &variable.name != before_name
                    || &variable.data_type != before_type
                    || before_default
                        .as_ref()
                        .is_some_and(|value| value != &variable.default)
                {
                    return Err(invalid("variable delta old value differs"));
                }
                if after_name.trim().is_empty() || after_name.len() > 1024 {
                    return Err(invalid("invalid variable name"));
                }
                if let Some(value) = after_default {
                    if !matches!(
                        value,
                        AuthorValue::Integer(_)
                            | AuthorValue::Number(_)
                            | AuthorValue::Boolean(_)
                            | AuthorValue::String(_)
                            | AuthorValue::Text(_)
                            | AuthorValue::Name(_)
                            | AuthorValue::Color(_)
                            | AuthorValue::Vector(_)
                    ) || std::mem::discriminant(value)
                        != std::mem::discriminant(&variable.default)
                    {
                        return Err(invalid(
                            "variable initial change requires the same scalar kind",
                        ));
                    }
                    value
                        .validate_type(variable.data_type)
                        .map_err(|error| invalid(error.to_string()))?;
                }
                let old_size = json_len(before_name) + before_default.as_ref().map_or(0, json_len);
                let new_size = json_len(after_name) + after_default.as_ref().map_or(0, json_len);
                let mut replacement = variable.clone();
                replacement.name.clone_from(after_name);
                if let Some(value) = after_default {
                    replacement.default.clone_from(value);
                }
                if self.node_indexes.is_some() {
                    state.aux_native = state
                        .aux_native
                        .checked_sub(node_budget::variable_native(variable)?)
                        .and_then(|n| {
                            n.checked_add(node_budget::variable_native(&replacement).ok()?)
                        })
                        .ok_or_else(|| invalid("variable native cache overflow"))?;
                }
                let (members, work) = self.variables.replace_exact(&id, variable, replacement)?;
                state.variables = members;
                state.collection_edit_stats = work;
                (old_size, new_size)
            }
            (
                "interfaces",
                MemberFields::Interface { name: before_name },
                MemberFields::Interface { name: after_name },
            ) => {
                let (id, interface) = self.interface_from_ref(&delta.target)?;
                if &interface.name != before_name {
                    return Err(invalid("interface delta old value differs"));
                }
                if after_name.trim().is_empty() || after_name.len() > 1024 {
                    return Err(invalid("invalid interface name"));
                }
                let mut replacement = interface.clone();
                replacement.name.clone_from(after_name);
                if self.node_indexes.is_some() {
                    state.aux_native = state
                        .aux_native
                        .checked_sub(node_budget::interface_native(interface)?)
                        .and_then(|n| {
                            n.checked_add(node_budget::interface_native(&replacement).ok()?)
                        })
                        .ok_or_else(|| invalid("interface native cache overflow"))?;
                }
                let (members, work) = self.interfaces.replace_exact(&id, interface, replacement)?;
                state.interfaces = members;
                state.collection_edit_stats = work;
                (json_len(before_name), json_len(after_name))
            }
            _ => return Err(invalid("member delta target/field kind differs")),
        };
        state.encoded_upper_bound = self
            .encoded_upper_bound
            .checked_sub(old_size)
            .and_then(|bytes| bytes.checked_add(new_size))
            .filter(|bytes| *bytes <= MAX_BODY_BYTES)
            .ok_or_else(|| invalid("member document budget exceeded"))?;
        state.refresh_retained_native()?;
        Ok(state)
    }

    pub(super) fn prepare_member(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_member_capture(asset, revision, request, None)
    }
    pub(super) fn prepare_member_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        // Function signatures also own entry/return/call-site pins. They are a
        // multi-node command, not an isolated declaration-field delta.
        if request.operation.as_str() == "behavior.interface_set"
            && self
                .interface_from_ref(&request.target)
                .ok()
                .is_some_and(|(_, interface)| {
                    interface.kind == InterfaceKind::Function && interface.graph.is_some()
                })
        {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "member author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("member owner or dry-run differs"));
        }
        let text = |key: &str| -> Result<Option<&str>, ProjectCommandError> {
            request
                .arguments
                .get(&name(key))
                .map(|value| match value {
                    SemanticValue::Text(value) => Ok(value.as_str()),
                    _ => Err(invalid("member field must be text")),
                })
                .transpose()
        };
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        let mut field = |property: &str, before: serde_json::Value, after: serde_json::Value| {
            if before != after {
                let change = |before, after| SemanticChange::PropertyChanged {
                    target: request.target.clone(),
                    property: name(property),
                    before: Some(SemanticValue::Text(
                        serde_json::to_string(&before).expect("typed member field"),
                    )),
                    after: Some(SemanticValue::Text(
                        serde_json::to_string(&after).expect("typed member field"),
                    )),
                };
                diff.changes.push(change(before.clone(), after.clone()));
                reverse_diff.changes.push(change(after, before));
            }
        };
        let (member, before, after) = if request.operation.as_str() == "behavior.variable_set" {
            let (_, variable) = self.variable_from_ref(&request.target)?;
            if let Some(value) = request.arguments.get(&name("behavior.type"))
                && public_interface::parse_pin_type_semantic(value)? != variable.data_type
            {
                return Ok(None);
            }
            let next_default = request
                .arguments
                .get(&name("behavior.value"))
                .map(behavior::parse_author_value)
                .transpose()?
                .unwrap_or_else(|| variable.default.clone());
            let changed_default = next_default != variable.default;
            if changed_default
                && (!matches!(
                    &next_default,
                    AuthorValue::Integer(_)
                        | AuthorValue::Number(_)
                        | AuthorValue::Boolean(_)
                        | AuthorValue::String(_)
                        | AuthorValue::Text(_)
                        | AuthorValue::Name(_)
                        | AuthorValue::Color(_)
                        | AuthorValue::Vector(_)
                ) || std::mem::discriminant(&next_default)
                    != std::mem::discriminant(&variable.default))
            {
                return Ok(None);
            }
            let next_name = text("behavior.name")?.unwrap_or(&variable.name).to_owned();
            field(
                "behavior.variable_name",
                json(&variable.name)?,
                json(&next_name)?,
            );
            if changed_default {
                field(
                    "behavior.variable_default",
                    json(&variable.default)?,
                    json(&next_default)?,
                );
            }
            (
                "variables",
                MemberFields::Variable {
                    name: variable.name.clone(),
                    data_type: variable.data_type,
                    default: changed_default.then(|| variable.default.clone()),
                },
                MemberFields::Variable {
                    name: next_name,
                    data_type: variable.data_type,
                    default: changed_default.then_some(next_default),
                },
            )
        } else {
            let (_, interface) = self.interface_from_ref(&request.target)?;
            if let Some(kind) = text("behavior.kind")? {
                let expected = match interface.kind {
                    InterfaceKind::Property => "property",
                    InterfaceKind::Command => "command",
                    InterfaceKind::Event => "event",
                    InterfaceKind::Function => "function",
                    InterfaceKind::Task => "task",
                };
                if kind != expected {
                    return Ok(None);
                }
            }
            if let Some(value) = request.arguments.get(&name("behavior.pure")) {
                let SemanticValue::Bool(value) = value else {
                    return Err(invalid("boolean purity required"));
                };
                if interface.kind != InterfaceKind::Function
                    || *value != (interface.purity == blueprint_definition::FunctionPurity::Pure)
                {
                    return Ok(None);
                }
            }
            if let Some(value) = text("behavior.visibility")? {
                let expected =
                    if interface.visibility == blueprint_definition::InterfaceVisibility::Public {
                        "public"
                    } else {
                        "private"
                    };
                if value != expected {
                    return Ok(None);
                }
            }
            for (key, ports) in [
                ("behavior.inputs", interface.inputs.as_slice()),
                ("behavior.outputs", interface.outputs.as_slice()),
            ] {
                if let Some(value) = request.arguments.get(&name(key)) {
                    let SemanticValue::List(values) = value else {
                        return Err(invalid("ports must be a list"));
                    };
                    if values.len() != ports.len() || values.len() > 256 {
                        return Ok(None);
                    }
                    let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                        &request.target.identity
                    else {
                        return Err(invalid("complete interface target required"));
                    };
                    for (value, port) in values.iter().zip(ports) {
                        let SemanticValue::Object(fields) = value else {
                            return Err(invalid("port must be an object"));
                        };
                        if fields.keys().any(|key| {
                            !matches!(
                                key.as_str(),
                                "behavior.name" | "behavior.type" | "behavior.port"
                            )
                        }) {
                            return Err(invalid("unknown port field"));
                        }
                        let expected = SemanticRef::document_path(
                            name("blueprint.interface_port"),
                            *document,
                            cell_semantics::SemanticPath::new(format!(
                                "{}/ports/{}",
                                path.as_str(),
                                port.id
                            ))
                            .expect("typed port path"),
                        );
                        if fields.get(&name("behavior.port"))
                            != Some(&SemanticValue::Reference(Box::new(expected)))
                            || fields.get(&name("behavior.name"))
                                != Some(&SemanticValue::Text(port.name.clone()))
                            || fields
                                .get(&name("behavior.type"))
                                .map(public_interface::parse_pin_type_semantic)
                                .transpose()?
                                != Some(port.data_type)
                        {
                            return Ok(None);
                        }
                    }
                }
            }
            for (key, expected) in [
                (
                    "behavior.graph",
                    interface.graph.map(|graph| {
                        graph_semantic_ref(
                            asset.into_raw(),
                            GraphTarget::Definition {
                                definition: self.base.document.definition().id,
                                graph,
                            },
                        )
                    }),
                ),
                (
                    "behavior.variable",
                    interface.variable.map(|id| {
                        behavior::member_ref(
                            asset.into_raw(),
                            self.base.document.definition().id,
                            "variables",
                            id,
                        )
                    }),
                ),
                (
                    "behavior.event",
                    interface.event.map(|id| {
                        behavior::member_ref(
                            asset.into_raw(),
                            self.base.document.definition().id,
                            "events",
                            id,
                        )
                    }),
                ),
            ] {
                if let Some(value) = request.arguments.get(&name(key)) {
                    let expected = expected
                        .map(|reference| SemanticValue::Reference(Box::new(reference)))
                        .unwrap_or(SemanticValue::Null);
                    if value != &expected {
                        return Ok(None);
                    }
                }
            }
            if request.arguments.contains_key(&name("behavior.mode")) {
                return Ok(None);
            }
            let next_name = text("behavior.name")?.unwrap_or(&interface.name).to_owned();
            field(
                "behavior.interface_name",
                json(&interface.name)?,
                json(&next_name)?,
            );
            (
                "interfaces",
                MemberFields::Interface {
                    name: interface.name.clone(),
                },
                MemberFields::Interface { name: next_name },
            )
        };
        let delta = MemberDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            member: member.into(),
            before,
            after,
        };
        if json_len(&delta) > MAX_DELTA_BYTES
            || json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES
        {
            return Ok(None);
        }
        capture_definition_candidate(candidate, self.apply_member(&delta, false)?);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}

impl Working {
    pub(super) fn prepare_override_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !crate::function_library::is_override_request(request) {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "library override author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("library override owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let SemanticValue::Text(property) =
            crate::project_adapter::argument(request, "blueprint.property_name")?
        else {
            return Err(invalid("property name must be text"));
        };
        let mut candidate = before.node.property.clone();
        crate::function_library::apply_override(
            self.schema_source(),
            &mut candidate,
            property,
            crate::project_adapter::argument(request, "blueprint.property_value")?,
        )?;
        self.validate_library_context(&candidate)?;
        // Compare the actual normalized author encoding. Canonical Number
        // normalization belongs to the owning reducer, not this proof hook.
        let encode_property = |property: &NodeProperty| {
            serde_json::to_vec(property).map_err(|error| invalid(error.to_string()))
        };
        if encode_property(&candidate)? != encode_property(&before.node.property)? {
            return Ok(None);
        }
        // The owning reducer validated the complete field address and value.
        // Recompute this proof against the authorized current body; it must
        // never become a transition/history delta, including for large nodes.
        let arguments =
            serde_json::to_vec(&request.arguments).map_err(|error| invalid(error.to_string()))?;
        let arguments_digest = db::BlobId::for_bytes(&arguments).hex();
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"library_override_noop": {
                "schema_version":1,"asset":asset,"revision":revision,
                "request_id":request.request_id,"target":request.target,"property":property,
                "arguments_digest":arguments_digest,
            }}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    pub(super) fn prepare_context_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !crate::function_library::is_context_request(request) {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "library context author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("library context owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let NodeProperty::LibraryCall(call) = &before.node.property else {
            return Err(invalid("library context requires LibraryCall"));
        };
        crate::function_library::validate_context_edit_target_with_bindings(
            self.schema_source(),
            call,
            |id| self.current_binding_kind(id),
        )?;
        let target = crate::function_library::parse_context_target(
            crate::project_adapter::argument(request, "blueprint.property_value")?,
        )?;
        if target != call.context_target {
            return Ok(None);
        }
        self.validate_library_context(&before.node.property)?;
        // Ephemeral exact proof: Project must recompute it after complete source,
        // permission and CAS checks; it is never an applicable history delta.
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"library_context_noop": {
                "schema_version":1,"asset":asset,"revision":revision,
                "request_id":request.request_id,"target":request.target,"context_target":target,
            }}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    pub(super) fn prepare_error_mode(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "incremental author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("library mode owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let (_, target, _id) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete library mode node required"))?;
        let GraphTarget::Definition { graph, .. } = target;
        let mode = crate::library_error_authoring::parse_error_mode(
            crate::project_adapter::argument(request, "blueprint.error_mode")?,
        )?;
        if matches!(&before.node.property, NodeProperty::LibraryCall(call) if call.error_mode == mode)
        {
            crate::library_error_authoring::validate_mode_target(
                self.schema_source(),
                graph,
                &before.node,
            )?;
            // An ephemeral proof, never a journal/recovery delta. Large existing
            // overrides need no encoding/copy just to prove the same mode. Only
            // is_noop_action may accept this exact proof, after recomputing it.
            return Ok(Some(ProjectDomainDeltaResult {
                delta: serde_json::json!({"library_error_mode_noop": {
                    "schema_version": 1,
                    "asset": asset,
                    "revision": revision,
                    "request_id": request.request_id,
                    "target": &request.target,
                    "mode": crate::library_error_authoring::error_mode_name(mode),
                }}),
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            }));
        }
        if json_len(&before.node) > MAX_DELTA_BYTES / 4 {
            return Ok(None);
        }
        let (after_node, after_presentation) = self.current_mode_candidate(
            graph,
            &before.node,
            before.presentation.as_ref(),
            mode,
            None,
        )?;
        let delta = NodeDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            edit: FieldDelta::LibraryErrorMode {
                before: Box::new(before.node.as_ref().clone()),
                after: Box::new(after_node),
                before_presentation: before.presentation.clone(),
                after_presentation,
            },
        };
        if json_len(&delta) > MAX_DELTA_BYTES {
            return Ok(None);
        }
        let applied = self.apply(&delta, false)?;
        let (_, after) = applied.image(&request.target)?;
        let before_editor = self.editor(&before);
        let after_editor = applied.editor(&after);
        let old_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            revision,
            &before_editor,
            &self.base.registry,
        )
        .author_node_family_snapshot(self.schema_source(), &before.node)
        .expect("indexed mode author node");
        let new_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("author revision exhausted"))?,
            &after_editor,
            &self.base.registry,
        )
        .author_node_family_snapshot(self.schema_source(), &after.node)
        .expect("mode retains author node");
        let mut diff = cell_semantics::diff_complete_snapshots(&old_snapshot, &new_snapshot)
            .map_err(|error| invalid(error.to_string()))?;
        let mut reverse_diff =
            cell_semantics::diff_complete_snapshots(&new_snapshot, &old_snapshot)
                .map_err(|error| invalid(error.to_string()))?;
        if before != after {
            let record = |image: &NodeImage| json(&(&image.node, &image.presentation));
            let old =
                SemanticValue::Text(serde_json::to_string(&record(&before)?).expect("mode image"));
            let new =
                SemanticValue::Text(serde_json::to_string(&record(&after)?).expect("mode image"));
            let change = |before, after| SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name("behavior.library_error_mode_record"),
                before: Some(before),
                after: Some(after),
            };
            diff.changes.insert(0, change(old.clone(), new.clone()));
            reverse_diff.changes.insert(0, change(new, old));
        }
        if json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES {
            return Ok(None);
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}
