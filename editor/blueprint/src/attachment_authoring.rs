//! One host-author transaction. Shared code is linked/read-only, never reconstructed as a writable Inline body.
use crate::behavior::{BehaviorHost, behavior_operation_schema, behavior_owner_ref};
use crate::*;
use cell_id::{CellId, IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectDomainSchema, ProjectErrorCode};
use cell_semantics::*;
use serde::Serialize;
use std::collections::BTreeMap;
#[derive(Clone, Copy)]
pub struct ResolvedAttachmentDefinition<'a> {
    pub document: CellId,
    pub definition: &'a BlueprintDefinition,
}
pub struct AttachmentApplyResult<R, L> {
    pub attachment: Option<BehaviorAttachment<R, L>>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}
fn fail(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}
fn name(text: &str) -> SemanticName {
    text.parse().unwrap()
}
fn prop(value: SemanticValue, mutable: bool) -> SemanticProperty {
    SemanticProperty {
        value,
        mutable,
        sensitive: false,
    }
}
pub fn attachment_ref(document: CellId, slot: BehaviorSlotId) -> SemanticRef {
    SemanticRef::document_path(
        name("behavior.attachment"),
        document,
        SemanticPath::new(format!("behavior/{slot}")).unwrap(),
    )
}
pub fn slot_member_ref(
    document: CellId,
    slot: BehaviorSlotId,
    group: &str,
    id: impl std::fmt::Display,
) -> SemanticRef {
    SemanticRef::document_path(
        name(if group == "variables" {
            "behavior.slot_variable"
        } else {
            "behavior.slot_binding"
        }),
        document,
        SemanticPath::new(format!("behavior/{slot}/{group}/{id}")).unwrap(),
    )
}
pub fn validate_attachment_content<R, L>(
    attachment: &BehaviorAttachment<R, L>,
    resolved: Option<ResolvedAttachmentDefinition<'_>>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let definition = match &attachment.source {
        BehaviorSource::Inline { definition } => definition,
        BehaviorSource::Shared { definition, .. } => {
            let resolved = resolved
                .ok_or_else(|| fail("Shared source requires an authorized resolved Library"))?;
            if *definition != resolved.definition.id {
                return Err(fail("Shared definition identity mismatch"));
            }
            resolved.definition
        }
    };
    attachment
        .validate_resolved(definition, Default::default())
        .map_err(|e| fail(e.to_string()))?;
    crate::behavior::validate_behavior_parts(definition, &attachment.slot, host)
}
pub fn attachment_operation_schema() -> ProjectDomainSchema {
    let mut schema = behavior_operation_schema();
    for operation in &mut schema.operations {
        match operation.action.operation.as_str() {
            "behavior.remove" => {
                operation.target_kinds.insert(name("behavior.attachment"));
            }
            "behavior.slot_initial_set" | "behavior.slot_initial_remove" => {
                operation
                    .target_kinds
                    .insert(name("behavior.slot_variable"));
            }
            "behavior.resource_bind" | "behavior.local_bind" => {
                operation.target_kinds.insert(name("behavior.slot_binding"));
            }
            _ => {}
        }
    }
    let mut source = schema
        .operations
        .iter()
        .find(|o| o.action.operation.as_str() == "behavior.resource_bind")
        .unwrap()
        .clone();
    source.action.operation = name("behavior.source_set");
    source.action.description = Some("Select an authorized exact/current Blueprint Library; behavior.definition is its complete Definition SemanticRef. Existing slot configuration is preserved and must validate against the selected definition. No signature/body cache is accepted.".into());
    source.target_kinds = [name("behavior.owner"), name("behavior.attachment")]
        .into_iter()
        .collect();
    source.action.parameters.push(SemanticParameter {
        name: name("behavior.definition"),
        label: "Library definition".into(),
        description: Some("Complete actual Library definition reference".into()),
        schema: SemanticValueSchema {
            required: true,
            kind: Some(SemanticValueKind::Reference),
            ..Default::default()
        },
    });
    let mut extraction = source.clone();
    extraction.action.operation = name("behavior.extract_shared");
    extraction.action.label = "提取共享蓝图库".into();
    extraction.action.parameters.clear();
    extraction.action.description=Some("Project ExtractDomainArtifact only: atomically create one real Library and replace this Inline attachment with its exact Shared source. Ordinary ApplySemanticAction is rejected.".into());
    extraction.target_kinds = [name("behavior.attachment")].into_iter().collect();
    schema.operations.push(extraction);
    for (key, kind, description) in [
        (
            "behavior.rebind",
            SemanticValueKind::Bool,
            "Explicitly replace a previous different code declaration and allocate a fresh SlotId; otherwise only same-code declaration preserves its slot.",
        ),
        (
            "behavior.targets",
            SemanticValueKind::List,
            "Up to4096 rows {behavior.binding:complete selected Library binding Ref,behavior.target:complete actual host local Ref}; unique bindings.",
        ),
        (
            "behavior.resources",
            SemanticValueKind::List,
            "Rows {behavior.binding:complete selected Library binding Ref,behavior.resource:typed resource Object}; unique bindings.",
        ),
        (
            "behavior.initial_values",
            SemanticValueKind::List,
            "Rows {behavior.variable:complete selected Library variable Ref,behavior.value:typed AuthorValue}; unique variable references.",
        ),
    ] {
        source.action.parameters.push(SemanticParameter {
            name: name(key),
            label: key.into(),
            description: Some(description.into()),
            schema: SemanticValueSchema {
                kind: Some(kind),
                ..Default::default()
            },
        });
    }
    schema.operations.push(source);
    schema
}
fn node(reference: SemanticRef, label: String, operations: &[&str]) -> SemanticNode {
    let schema = attachment_operation_schema();
    SemanticNode {
        kind: reference.kind.clone(),
        reference,
        label,
        description: None,
        state: SemanticState {
            enabled: true,
            ..Default::default()
        },
        properties: BTreeMap::new(),
        relations: vec![],
        origin: None,
        affordances: schema
            .operations
            .into_iter()
            .filter(|op| operations.contains(&op.action.operation.as_str()))
            .map(|op| op.action)
            .collect(),
    }
}
fn contained(node: &mut SemanticNode, parent: SemanticRef) {
    node.relations.push(SemanticRelation {
        kind: name("semantic.contained_by"),
        source: node.reference.clone(),
        target: parent,
        label: None,
    });
}
fn metadata(value: &impl Serialize) -> Result<SemanticValue, ProjectCommandError> {
    let value = serde_json::to_string(value).map_err(|e| fail(e.to_string()))?;
    if value.len() > 32 * 1024 * 1024 {
        return Err(fail("attachment projection byte budget exceeded"));
    }
    Ok(SemanticValue::Text(value))
}
pub fn shared_attachment_snapshot<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    revision: u64,
    current: Option<&BehaviorAttachment<R, L>>,
    resolved: Option<ResolvedAttachmentDefinition<'_>>,
    host: &impl BehaviorHost<R, L>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let Some(current) = current else {
        let mut snapshot =
            crate::behavior::shared_behavior_snapshot(document, revision, None, host)?;
        add_source_affordance(&mut snapshot);
        return Ok(snapshot);
    };
    validate_attachment_content(current, resolved, host)?;
    let mut snapshot = if let BehaviorSource::Inline { definition } = &current.source {
        crate::behavior::shared_behavior_snapshot(
            document,
            revision,
            Some(&EmbeddedBehavior {
                definition: definition.clone(),
                slot: current.slot.clone(),
            }),
            host,
        )?
    } else {
        let mut s = SemanticSnapshot::new(name("cell.blueprint"), revision);
        s.nodes.push(node(
            behavior_owner_ref(document),
            "Behavior".into(),
            &["behavior.ensure"],
        ));
        s
    };
    let reference = attachment_ref(document, current.slot_id);
    let mut attachment = node(
        reference.clone(),
        "Behavior attachment".into(),
        &["behavior.remove"],
    );
    contained(&mut attachment, behavior_owner_ref(document));
    attachment.properties.insert(
        name("behavior.slot_id"),
        prop(SemanticValue::Text(current.slot_id.to_string()), false),
    );
    attachment.properties.insert(
        name("behavior.attachment_record"),
        prop(metadata(current)?, false),
    );
    attachment.properties.insert(
        name("behavior.source_kind"),
        prop(
            SemanticValue::Text(
                if current.inline_definition().is_some() {
                    "inline"
                } else {
                    "shared"
                }
                .into(),
            ),
            false,
        ),
    );
    if let Some(resolved) = resolved {
        if matches!(current.source, BehaviorSource::Shared { .. }) {
            attachment.properties.insert(
                name("behavior.definition_source"),
                prop(
                    SemanticValue::Reference(Box::new(crate::behavior::definition_ref(
                        resolved.document,
                        resolved.definition.id,
                    ))),
                    false,
                ),
            );
        }
    }
    if current.inline_definition().is_some() {
        attachment.affordances.push(
            attachment_operation_schema()
                .operations
                .into_iter()
                .find(|o| o.action.operation.as_str() == "behavior.extract_shared")
                .unwrap()
                .action,
        );
    }
    snapshot.nodes.push(attachment);
    if let BehaviorSource::Shared { .. } = &current.source {
        let d = resolved.unwrap().definition;
        for variable in &d.variables {
            let mut n = node(
                slot_member_ref(document, current.slot_id, "variables", variable.id),
                variable.name.clone(),
                &["behavior.slot_initial_set", "behavior.slot_initial_remove"],
            );
            contained(&mut n, reference.clone());
            n.properties.insert(
                name("behavior.type"),
                prop(
                    crate::public_interface::pin_type_semantic(variable.data_type),
                    false,
                ),
            );
            n.properties.insert(
                name("behavior.value"),
                prop(
                    crate::behavior::author_value_semantic(
                        current
                            .slot
                            .initial_values
                            .get(&variable.id)
                            .unwrap_or(&variable.default),
                    ),
                    true,
                ),
            );
            snapshot.nodes.push(n);
        }
        for binding in &d.bindings {
            let mut n = node(
                slot_member_ref(document, current.slot_id, "bindings", binding.id),
                binding.name.clone(),
                if binding.kind == BindingKind::Resource {
                    &["behavior.resource_bind"]
                } else {
                    &["behavior.local_bind"]
                },
            );
            contained(&mut n, reference.clone());
            n.properties.insert(
                name("behavior.binding_kind"),
                prop(
                    SemanticValue::Text(
                        if binding.kind == BindingKind::Resource {
                            "resource"
                        } else {
                            "local_target"
                        }
                        .into(),
                    ),
                    false,
                ),
            );
            if let Some(resource) = current.slot.resources.get(&binding.id) {
                n.properties
                    .insert(name("behavior.resource"), prop(metadata(resource)?, true));
            }
            if let Some(target) = current.slot.targets.get(&binding.id) {
                n.properties
                    .insert(name("behavior.target"), prop(metadata(target)?, true));
            }
            snapshot.nodes.push(n);
        }
    }
    add_source_affordance(&mut snapshot);
    snapshot.canonicalize();
    Ok(snapshot)
}
fn add_source_affordance(snapshot: &mut SemanticSnapshot) {
    let action = attachment_operation_schema()
        .operations
        .into_iter()
        .find(|o| o.action.operation.as_str() == "behavior.source_set")
        .unwrap()
        .action;
    for node in &mut snapshot.nodes {
        if matches!(node.kind.as_str(), "behavior.owner" | "behavior.attachment") {
            node.affordances.push(action.clone());
        }
    }
}
/// Author request dependency reads are supplied by Project before the reducer.
pub fn requested_attachment_source_requirements<R, L>(
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
    host: &impl BehaviorHost<R, L>,
    reference: impl Fn(&R) -> cell_project::ProjectDomainAssetReference,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    if request.operation.as_str() != "behavior.source_set" {
        return Ok(cell_project::ProjectDomainRelationCheck::Complete);
    }
    let value = request
        .arguments
        .get(&name("behavior.resource"))
        .ok_or_else(|| fail("behavior.resource required"))?;
    let resource = host.resource_from_value(value)?;
    let canonical = reference(&resource);
    if canonical
        .expected_kind
        .as_ref()
        .is_some_and(|kind| *kind != crate::library_document::library_asset_kind())
    {
        return Err(fail("source requires blueprint_library kind"));
    }
    let mut references = vec![canonical.clone()];
    if let Some(value) = request.arguments.get(&name("behavior.resources")) {
        let SemanticValue::List(rows) = value else {
            return Err(fail("resource rows must be List"));
        };
        if rows.len() > 4096 {
            return Err(fail("resource rows budget"));
        }
        for row in rows {
            let SemanticValue::Object(row) = row else {
                return Err(fail("resource row Object required"));
            };
            let value = row
                .get(&name("behavior.resource"))
                .ok_or_else(|| fail("resource row value missing"))?;
            references.push(reference(&host.resource_from_value(value)?));
        }
    }
    let loaded = if let Some(pin) = canonical.pinned_revision {
        descriptors
            .get(canonical.asset, Some(pin))
            .map(|d| d.bytes.as_ref())
    } else {
        descriptors
            .get_author(canonical.asset)
            .map(|d| d.bytes.as_ref())
    };
    if let Some(bytes) = loaded {
        let library = crate::library_document::decode_library(bytes)?;
        for requirement in library.requirements.bindings.values() {
            if let BindingRequirement::Resource {
                default: Some(resource),
                ..
            } = requirement
            {
                references.push(resource.clone());
            }
        }
    }
    require_resource_sources(references, descriptors)
}
/// One candidate, one Project command; Shared selection never copies Library code.
pub fn apply_attachment_request_with_sources<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    revision: u64,
    current: Option<&BehaviorAttachment<R, L>>,
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
    host: &impl BehaviorHost<R, L>,
    reference: impl Fn(&R) -> cell_project::ProjectDomainAssetReference,
) -> Result<AttachmentApplyResult<R, L>, ProjectCommandError> {
    apply_attachment_request_with_sources_mode(
        document,
        revision,
        current,
        request,
        descriptors,
        host,
        reference,
        false,
    )
}
pub fn apply_attachment_request_with_sources_mode<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    revision: u64,
    current: Option<&BehaviorAttachment<R, L>>,
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
    host: &impl BehaviorHost<R, L>,
    reference: impl Fn(&R) -> cell_project::ProjectDomainAssetReference,
    main_events: bool,
) -> Result<AttachmentApplyResult<R, L>, ProjectCommandError> {
    let old = if let Some(a) = current.filter(|a| a.inline_definition().is_none()) {
        Some(crate::attachment_resolution::resolve_attachment_definition(
            a,
            descriptors,
            &reference,
        )?)
    } else {
        None
    };
    let resolved = old.as_ref().map(|s| ResolvedAttachmentDefinition {
        document: s.document,
        definition: &s.definition,
    });
    if request.operation.as_str() != "behavior.source_set" {
        return apply_attachment_request_mode(
            document,
            revision,
            current,
            request,
            resolved,
            host,
            main_events,
        );
    }
    if request.expected_revision != Some(revision) || request.dry_run {
        return Err(fail(
            "source selection requires current revision and Project prepare",
        ));
    }
    let before = shared_attachment_snapshot(document, revision, current, resolved, host)?;
    if !before.nodes.iter().any(|n| {
        n.reference == request.target
            && n.affordances
                .iter()
                .any(|a| a.operation == request.operation)
    }) {
        return Err(fail("source target is stale"));
    }
    if request.arguments.keys().any(|key| {
        ![
            "behavior.resource",
            "behavior.definition",
            "behavior.rebind",
            "behavior.targets",
            "behavior.resources",
            "behavior.initial_values",
        ]
        .contains(&key.as_str())
    }) {
        return Err(fail("unknown source selection argument"));
    }
    let resource = host.resource_from_value(
        request
            .arguments
            .get(&name("behavior.resource"))
            .ok_or_else(|| fail("resource required"))?,
    )?;
    let SemanticValue::Reference(defref) = request
        .arguments
        .get(&name("behavior.definition"))
        .ok_or_else(|| fail("definition required"))?
    else {
        return Err(fail("complete definition reference required"));
    };
    let canonical = reference(&resource);
    let SemanticIdentity::DocumentPath {
        document: source_document,
        path,
    } = &defref.identity
    else {
        return Err(fail("definition path required"));
    };
    let definition = path
        .as_str()
        .strip_prefix("behavior/")
        .and_then(|id| id.parse::<DefinitionId>().ok())
        .ok_or_else(|| fail("definition path invalid"))?;
    if **defref != crate::behavior::definition_ref(canonical.asset.into_raw(), definition)
        || *source_document != canonical.asset.into_raw()
    {
        return Err(fail("definition/resource full identity mismatch"));
    }
    let same_code = current.is_some_and(|a| match &a.source {
        BehaviorSource::Shared {
            resource: old,
            definition: old_definition,
        } => reference(old).asset == canonical.asset && *old_definition == definition,
        _ => false,
    });
    let rebind = match request.arguments.get(&name("behavior.rebind")) {
        None => false,
        Some(SemanticValue::Bool(v)) => *v,
        _ => return Err(fail("rebind must be Boolean")),
    };
    if current.is_some() && !same_code && !rebind {
        return Err(fail(
            "different code declaration requires explicit rebind and complete initial bindings",
        ));
    }
    let mut candidate = BehaviorAttachment {
        slot_id: if same_code {
            current.unwrap().slot_id
        } else {
            SystemIdGenerator.generate()
        },
        source: BehaviorSource::Shared {
            resource,
            definition,
        },
        slot: if same_code {
            current.unwrap().slot.clone()
        } else {
            Default::default()
        },
    };
    let source = crate::attachment_resolution::resolve_attachment_definition(
        &candidate,
        descriptors,
        &reference,
    )?;
    let mut rows = 0usize;
    for (key, target_key, group) in [
        ("behavior.targets", "behavior.target", "bindings"),
        ("behavior.resources", "behavior.resource", "bindings"),
        ("behavior.initial_values", "behavior.value", "variables"),
    ] {
        let Some(value) = request.arguments.get(&name(key)) else {
            continue;
        };
        let SemanticValue::List(items) = value else {
            return Err(fail("initial configuration rows must be List"));
        };
        rows = rows.saturating_add(items.len());
        if rows > 4096 {
            return Err(fail("initial binding row budget exceeded"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            let SemanticValue::Object(fields) = item else {
                return Err(fail("initial binding row Object required"));
            };
            let symbol_key = if group == "variables" {
                "behavior.variable"
            } else {
                "behavior.binding"
            };
            if fields.len() != 2
                || !fields.contains_key(&name(symbol_key))
                || !fields.contains_key(&name(target_key))
            {
                return Err(fail("binding row missing/unknown fields"));
            }
            let Some(SemanticValue::Reference(symbol)) = fields.get(&name(symbol_key)) else {
                return Err(fail("complete Library member Ref required"));
            };
            if !seen.insert((**symbol).clone()) {
                return Err(fail("duplicate initial binding row"));
            }
            let value = &fields[&name(target_key)];
            if group == "variables" {
                let variable = source
                    .definition
                    .variables
                    .iter()
                    .find(|v| {
                        crate::behavior::member_ref(
                            source.document,
                            source.definition.id,
                            "variables",
                            v.id,
                        ) == **symbol
                    })
                    .ok_or_else(|| fail("foreign/stale initial variable"))?;
                candidate
                    .slot
                    .initial_values
                    .insert(variable.id, crate::behavior::parse_author_value(value)?);
            } else {
                let binding = source
                    .definition
                    .bindings
                    .iter()
                    .find(|b| {
                        crate::behavior::member_ref(
                            source.document,
                            source.definition.id,
                            "bindings",
                            b.id,
                        ) == **symbol
                    })
                    .ok_or_else(|| fail("foreign/stale Library binding"))?;
                if key == "behavior.targets" {
                    if binding.kind != BindingKind::LocalTarget {
                        return Err(fail("resource binding cannot receive local target"));
                    }
                    let SemanticValue::Reference(target) = value else {
                        return Err(fail("complete host local target Ref required"));
                    };
                    let local = host.local_from_reference(target)?;
                    host.validate_local(&local)?;
                    candidate.slot.targets.insert(binding.id, local);
                } else {
                    if binding.kind != BindingKind::Resource {
                        return Err(fail("local binding cannot receive resource"));
                    }
                    let resource = host.resource_from_value(value)?;
                    host.validate_resource(&resource)?;
                    candidate.slot.resources.insert(binding.id, resource);
                }
            }
        }
    }
    if let Some(requirements) = &source.requirements {
        for (id, requirement) in &requirements.bindings {
            match requirement {
                BindingRequirement::Local { object_kind } => {
                    let target = candidate.slot.targets.get(id).ok_or_else(|| {
                        fail("required local target missing from source selection")
                    })?;
                    if host.local_object_kind(target)? != *object_kind {
                        return Err(fail("local target does not implement Library category"));
                    }
                }
                BindingRequirement::Resource { default, .. } => {
                    if !candidate.slot.resources.contains_key(id) {
                        let default = default.as_ref().ok_or_else(|| {
                            fail("required resource missing from source selection")
                        })?;
                        let value = crate::behavior::resource_reference_semantic(default)?;
                        let resource = host.resource_from_value(&value)?;
                        host.validate_resource(&resource)?;
                        candidate.slot.resources.insert(*id, resource);
                    }
                }
            }
        }
    }
    if let Some(requirements) = &source.requirements {
        if validate_attachment_binding_requirements(
            &candidate,
            requirements,
            descriptors,
            host,
            &reference,
        )? != cell_project::ProjectDomainRelationCheck::Complete
        {
            return Err(fail(
                "source selection resource proof not loaded by Project",
            ));
        }
    }
    let nextsource = Some(ResolvedAttachmentDefinition {
        document: source.document,
        definition: &source.definition,
    });
    validate_attachment_content(&candidate, nextsource, host)?;
    let after = shared_attachment_snapshot(
        document,
        revision
            .checked_add(1)
            .ok_or_else(|| fail("revision exhausted"))?,
        Some(&candidate),
        nextsource,
        host,
    )?;
    Ok(AttachmentApplyResult {
        attachment: Some(candidate),
        diff: diff_complete_snapshots(&before, &after).map_err(|e| fail(e.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before).map_err(|e| fail(e.to_string()))?,
    })
}
pub fn apply_attachment_request<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    revision: u64,
    current: Option<&BehaviorAttachment<R, L>>,
    request: &SemanticActionRequest,
    resolved: Option<ResolvedAttachmentDefinition<'_>>,
    host: &impl BehaviorHost<R, L>,
) -> Result<AttachmentApplyResult<R, L>, ProjectCommandError> {
    apply_attachment_request_mode(document, revision, current, request, resolved, host, false)
}
pub fn apply_attachment_request_mode<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    revision: u64,
    current: Option<&BehaviorAttachment<R, L>>,
    request: &SemanticActionRequest,
    resolved: Option<ResolvedAttachmentDefinition<'_>>,
    host: &impl BehaviorHost<R, L>,
    main_events: bool,
) -> Result<AttachmentApplyResult<R, L>, ProjectCommandError> {
    cell_project::validate_domain_request(&attachment_operation_schema(), request)?;
    if request.expected_revision != Some(revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "attachment revision changed",
        ));
    }
    if request.dry_run {
        return Err(fail("dry run belongs to Project prepare"));
    }
    let next = revision
        .checked_add(1)
        .ok_or_else(|| fail("revision exhausted"))?;
    let before = shared_attachment_snapshot(document, revision, current, resolved, host)?;
    let target = before
        .nodes
        .iter()
        .find(|n| n.reference == request.target)
        .ok_or_else(|| fail("attachment target is stale"))?;
    if !target
        .affordances
        .iter()
        .any(|a| a.operation == request.operation)
    {
        return Err(fail("attachment operation unavailable"));
    }
    let attachment = match current {
        Some(a)
            if request.operation.as_str() == "behavior.remove"
                && request.target == attachment_ref(document, a.slot_id) =>
        {
            None
        }
        Some(a) if matches!(a.source, BehaviorSource::Inline { .. }) => {
            let legacy = EmbeddedBehavior {
                definition: a.inline_definition().unwrap().clone(),
                slot: a.slot.clone(),
            };
            let applied = crate::behavior::apply_behavior_request(
                document,
                revision,
                Some(&legacy),
                request,
                host,
            )?;
            applied
                .behavior
                .map(|b| BehaviorAttachment::from_inline(a.slot_id, b))
        }
        None => {
            let applied =
                crate::behavior::apply_behavior_request(document, revision, None, request, host)?;
            let mut behavior = applied.behavior;
            if main_events && let Some(body) = &mut behavior {
                let main = body.definition.graphs[0].id;
                body.definition =
                    crate::main_event_graph::plan_main_event_graph(&body.definition, main)?
                        .definition;
            }
            behavior.map(|body| BehaviorAttachment::from_inline(SystemIdGenerator.generate(), body))
        }
        Some(a) => {
            let mut candidate = a.clone();
            let get = |key: &str| {
                request
                    .arguments
                    .get(&name(key))
                    .ok_or_else(|| fail(format!("{key} required")))
            };
            let last = || -> Result<&str, ProjectCommandError> {
                let SemanticIdentity::DocumentPath { path, .. } = &request.target.identity else {
                    return Err(fail("slot member path required"));
                };
                path.as_str()
                    .rsplit('/')
                    .next()
                    .ok_or_else(|| fail("slot member identity missing"))
            };
            match request.operation.as_str() {
                "behavior.ensure" => {}
                "behavior.slot_initial_set" => {
                    let id = last()?
                        .parse::<VariableId>()
                        .map_err(|_| fail("variable identity invalid"))?;
                    candidate.slot.initial_values.insert(
                        id,
                        crate::behavior::parse_author_value(get("behavior.value")?)?,
                    );
                }
                "behavior.slot_initial_remove" => {
                    let id = last()?
                        .parse::<VariableId>()
                        .map_err(|_| fail("variable identity invalid"))?;
                    candidate.slot.initial_values.remove(&id);
                }
                "behavior.resource_bind" => {
                    let id = last()?
                        .parse::<BindingId>()
                        .map_err(|_| fail("binding identity invalid"))?;
                    let resource = host.resource_from_value(get("behavior.resource")?)?;
                    host.validate_resource(&resource)?;
                    candidate.slot.resources.insert(id, resource);
                }
                "behavior.local_bind" => {
                    let id = last()?
                        .parse::<BindingId>()
                        .map_err(|_| fail("binding identity invalid"))?;
                    let SemanticValue::Reference(reference) = get("behavior.target")? else {
                        return Err(fail("local target reference required"));
                    };
                    let target = host.local_from_reference(reference)?;
                    host.validate_local(&target)?;
                    candidate.slot.targets.insert(id, target);
                }
                _ => {
                    return Err(fail(
                        "Shared code must be edited at its actual Library source",
                    ));
                }
            }
            validate_attachment_content(&candidate, resolved, host)?;
            Some(candidate)
        }
    };
    let after = shared_attachment_snapshot(document, next, attachment.as_ref(), resolved, host)?;
    Ok(AttachmentApplyResult {
        attachment,
        diff: diff_complete_snapshots(&before, &after).map_err(|e| fail(e.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before).map_err(|e| fail(e.to_string()))?,
    })
}

/// Authorized query metadata only; it never changes an owner Slot or persistent Diff.
pub fn enrich_attachment_slot_requirements<R>(
    snapshot: &mut SemanticSnapshot,
    document: CellId,
    slot: BehaviorSlotId,
    requirements: &LibraryRequirements<R>,
) {
    for (id, requirement) in &requirements.bindings {
        let reference = slot_member_ref(document, slot, "bindings", id);
        let Some(node) = snapshot.nodes.iter_mut().find(|n| n.reference == reference) else {
            continue;
        };
        match requirement {
            BindingRequirement::Local { object_kind } => {
                node.properties.insert(
                    name("behavior.object_kind"),
                    prop(
                        SemanticValue::Text(
                            serde_json::to_value(object_kind)
                                .unwrap()
                                .as_str()
                                .unwrap()
                                .into(),
                        ),
                        false,
                    ),
                );
            }
            BindingRequirement::Resource { resource_kind, .. } => {
                node.properties.insert(
                    name("behavior.resource_kind"),
                    prop(
                        SemanticValue::Text(
                            serde_json::to_value(resource_kind)
                                .unwrap()
                                .as_str()
                                .unwrap()
                                .into(),
                        ),
                        false,
                    ),
                );
            }
        }
    }
}

/// Small editor forms consume one source table per attachment, not one clone per
/// variable. Query pruning explicitly omits large metadata; code remains queryable
/// at its separately authorized Library source.
pub fn enrich_attachment_slot_types(
    snapshot: &mut SemanticSnapshot,
    document: CellId,
    slot: BehaviorSlotId,
    definition: &BlueprintDefinition,
) {
    let reference = attachment_ref(document, slot);
    let Some(node) = snapshot.nodes.iter_mut().find(|n| n.reference == reference) else {
        return;
    };
    node.properties.insert(
        name("behavior.types"),
        prop(
            crate::public_interface::semantic_json(
                &serde_json::to_value(&definition.types).expect("pure type table"),
            ),
            false,
        ),
    );
    let imported = definition
        .imports
        .iter()
        .filter(|i| !i.signature.required_types.is_empty())
        .map(|i| {
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.import"),
                    SemanticValue::Text(i.id.to_string()),
                ),
                (
                    name("behavior.signature"),
                    crate::public_interface::signature_value(&i.signature),
                ),
            ]))
        })
        .collect();
    node.properties.insert(
        name("behavior.import_types"),
        prop(SemanticValue::List(imported), false),
    );
}

fn require_resource_sources(
    references: impl IntoIterator<Item = cell_project::ProjectDomainAssetReference>,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    let mut saved = Vec::new();
    let mut author = Vec::new();
    for reference in references {
        if let Some(pin) = reference.pinned_revision {
            if descriptors.get(reference.asset, Some(pin)).is_none() {
                saved.push(reference);
            }
        } else if descriptors.get_author(reference.asset).is_none() {
            author.push(reference);
        }
    }
    Ok(crate::public_interface::merge_relation_checks([
        cell_project::ProjectDomainRelationCheck::Require(saved),
        cell_project::ProjectDomainRelationCheck::RequireAuthor(author),
    ]))
}
/// Resolved Shared category checks are authority supplied by the host and Project,
/// never a client label or copied object tree.
pub fn validate_attachment_binding_requirements<R, L>(
    attachment: &BehaviorAttachment<R, L>,
    requirements: &LibraryRequirements<cell_project::ProjectDomainAssetReference>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    host: &impl BehaviorHost<R, L>,
    reference: impl Fn(&R) -> cell_project::ProjectDomainAssetReference,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    let refs = attachment
        .slot
        .resources
        .values()
        .map(&reference)
        .collect::<Vec<_>>();
    let missing = require_resource_sources(refs, descriptors)?;
    if missing != cell_project::ProjectDomainRelationCheck::Complete {
        return Ok(missing);
    }
    for (id, requirement) in &requirements.bindings {
        match requirement {
            BindingRequirement::Local { object_kind } => {
                // An author can retain a declaration while its deleted local
                // target needs rebinding. Runtime preparation remains strict.
                let Some(local) = attachment.slot.targets.get(id) else {
                    continue;
                };
                host.validate_local(local)?;
                if host.local_object_kind(local)? != *object_kind {
                    return Err(fail("actual local category differs from Library contract"));
                }
            }
            BindingRequirement::Resource { resource_kind, .. } => {
                let resource = reference(
                    attachment
                        .slot
                        .resources
                        .get(id)
                        .ok_or_else(|| fail("required resource binding missing"))?,
                );
                let (kind, project) = if let Some(pin) = resource.pinned_revision {
                    let descriptor = descriptors
                        .get(resource.asset, Some(pin))
                        .ok_or_else(|| fail("resource pin descriptor missing"))?;
                    (&descriptor.kind, descriptors.project())
                } else {
                    let descriptor = descriptors
                        .get_author(resource.asset)
                        .ok_or_else(|| fail("resource author descriptor missing"))?;
                    (&descriptor.kind, Some(descriptor.project))
                };
                if project != descriptors.project()
                    || crate::library_document::resource_kind_for_asset(kind)? != *resource_kind
                {
                    return Err(fail("resource category differs from Library contract"));
                }
            }
        }
    }
    Ok(cell_project::ProjectDomainRelationCheck::Complete)
}
