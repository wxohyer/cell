//! Host-neutral typed shell for UI, Scene and Prefab embedded Blueprint edits.
use super::*;

/// The owning adapter validates the complete host at cold initialization, then
/// freezes its exact attachment locations, slots, bindings and all references.
/// Action/delta checks are bounded typed checks, never host codecs/snapshots.
pub trait EmbeddedBlueprintHost: Send + Sync {
    fn schema(&self) -> &'static str;
    fn max_document_bytes(&self) -> usize;
    fn validate_locations(
        &self,
        definitions: &[BlueprintDefinition],
    ) -> Result<(), ProjectCommandError>;
    /// Applicability only: unsupported host-sensitive edits retain the complete
    /// owning adapter path instead of being rejected by a frozen shell.
    fn supports_action(&self, _request: &SemanticActionRequest) -> bool {
        true
    }
    fn validate_action(
        &self,
        definition: DefinitionId,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError>;
    fn validate_delta(
        &self,
        definition: DefinitionId,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError>;
    /// Replace only validated inline definitions in the immutable typed/raw shell.
    /// Host/slot/binding fields must remain exact. This runs only on materialization.
    fn encode_with_definitions(&self, definitions: &[BlueprintDefinition]) -> Vec<u8>;
}

/// Checks payload scope and restricts ordinary scalar edits from changing a
/// binding/reference or signature. LibraryErrorMode is checked by the Working
/// reducer against the actual unchanged callable contract and exact Pin images.
/// The host remains responsible for its owning slot/location/binding proof.
pub fn validate_embedded_blueprint_delta(
    asset: AssetId,
    definition: DefinitionId,
    delta: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    validate_scoped_blueprint_delta(asset, definition, delta, false)
}
fn validate_scoped_blueprint_delta(
    asset: AssetId,
    definition: DefinitionId,
    delta: &serde_json::Value,
    standalone: bool,
) -> Result<(), ProjectCommandError> {
    if delta.get("node_insert").is_some() || delta.get("node_delete").is_some() {
        return Err(invalid(
            "standalone node insert is unavailable for embedded/Library hosts",
        ));
    }
    if delta.get("topology").is_some() {
        return Err(invalid(
            "standalone topology delta is unavailable for embedded hosts",
        ));
    }
    let scope = |reference: &SemanticRef| -> Result<(), ProjectCommandError> {
        let scoped = parse_graph_target(reference)
            .or_else(|| parse_node_target(reference).map(|(owner, graph, _)| (owner, graph)));
        if let Some((
            owner,
            GraphTarget::Definition {
                definition: target, ..
            },
        )) = scoped
            && owner == asset.into_raw()
            && target == definition
        {
            return Ok(());
        }
        Err(invalid(
            "embedded delta requires exact owning definition Ref",
        ))
    };
    if delta.get("moves").is_some() {
        if json_len(delta) > MAX_MOVE_DELTA_BYTES {
            return Err(invalid("embedded move budget exceeded"));
        }
        let batch: MoveBatch =
            serde_json::from_value(delta.clone()).map_err(|error| invalid(error.to_string()))?;
        if batch.schema_version != 1
            || batch.asset != asset
            || batch.moves.is_empty()
            || batch.moves.len() > DefinitionLimits::default().nodes
        {
            return Err(invalid("embedded move shape differs"));
        }
        scope(&batch.graph)?;
        let mut seen = std::collections::BTreeSet::new();
        for movement in &batch.moves {
            scope(&movement.target)?;
            let (_, graph, node) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("complete paired node Ref required"))?;
            if Some(graph) != parse_graph_target(&batch.graph).map(|(_, graph)| graph)
                || !seen.insert(node)
            {
                return Err(invalid("embedded paired graph/identity differs"));
            }
        }
        return Ok(());
    }
    if json_len(delta) > MAX_DELTA_BYTES {
        return Err(invalid("embedded scalar budget exceeded"));
    }
    if delta.get("member").is_some() {
        let member: MemberDelta =
            serde_json::from_value(delta.clone()).map_err(|error| invalid(error.to_string()))?;
        if member.schema_version != 1 || member.asset != asset {
            return Err(invalid("embedded member owner differs"));
        }
        let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
            &member.target.identity
        else {
            return Err(invalid("complete member Ref required"));
        };
        let valid = match member.member.as_str() {
            "variables" => path
                .as_str()
                .strip_prefix(&format!("behavior/{definition}/variables/"))
                .and_then(|id| id.parse::<VariableId>().ok())
                .is_some_and(|id| {
                    behavior::member_ref(*document, definition, "variables", id) == member.target
                }),
            "interfaces" => path
                .as_str()
                .strip_prefix(&format!("behavior/{definition}/interfaces/"))
                .and_then(|id| id.parse::<ExportId>().ok())
                .is_some_and(|id| {
                    behavior::member_ref(*document, definition, "interfaces", id) == member.target
                }),
            _ => false,
        };
        if !valid || *document != asset.into_raw() {
            return Err(invalid("embedded member location differs"));
        }
        match (&member.before, &member.after) {
            (MemberFields::Interface { .. }, MemberFields::Interface { .. })
                if member.member == "interfaces" => {}
            (
                MemberFields::Variable {
                    data_type: a,
                    default: before,
                    ..
                },
                MemberFields::Variable {
                    data_type: b,
                    default: after,
                    ..
                },
            ) if member.member == "variables" => {
                if a != b || before.is_some() != after.is_some() {
                    return Err(invalid("member signature cannot change"));
                }
                if let (Some(before), Some(after)) = (before, after) {
                    let scalar = |value: &AuthorValue| {
                        matches!(
                            value,
                            AuthorValue::Integer(_)
                                | AuthorValue::Number(_)
                                | AuthorValue::Boolean(_)
                                | AuthorValue::String(_)
                                | AuthorValue::Text(_)
                                | AuthorValue::Name(_)
                                | AuthorValue::Color(_)
                                | AuthorValue::Vector(_)
                        )
                    };
                    if !scalar(before)
                        || !scalar(after)
                        || std::mem::discriminant(before) != std::mem::discriminant(after)
                    {
                        return Err(invalid("member cannot change binding/reference/kind"));
                    }
                }
            }
            _ => return Err(invalid("member field kind differs")),
        }
        return Ok(());
    }
    let node: NodeDelta =
        serde_json::from_value(delta.clone()).map_err(|error| invalid(error.to_string()))?;
    if node.schema_version != 1 || node.asset != asset {
        return Err(invalid("embedded node owner differs"));
    }
    scope(&node.target)?;
    if parse_node_target(&node.target).is_none() {
        return Err(invalid("node delta requires complete node Ref"));
    }
    // LibraryCall properties are admitted structurally here; the original
    // owning Working::transition then verifies exact import/function/mode,
    // scalar/typed overrides and context BindingId against its frozen Definition.
    if let FieldDelta::Property { before, after } = &node.edit
        && ((!(scalar(before) || standalone && fixed_property(before))
            || !(scalar(after) || standalone && fixed_property(after)))
            && !matches!(
                (before, after),
                (NodeProperty::LibraryCall(_), NodeProperty::LibraryCall(_))
            )
            || std::mem::discriminant(before) != std::mem::discriminant(after))
    {
        return Err(invalid("node cannot change binding/reference/kind"));
    }
    Ok(())
}

/// Strict closed-project codec admission, independent of a current working
/// root. This validates the existing variant/owner/scope/local payload shape;
/// exact old values and source/host relations still belong to actual replay.
/// No Definition materialization, history replay, or new codec is introduced.
pub fn validate_persisted_blueprint_delta(
    asset: AssetId,
    delta: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if delta.get("wire_noop").is_some() || delta.get("property_noop").is_some() {
        return Err(invalid("no-op proof cannot enter persistent history"));
    }
    if delta.get("node_insert").is_some() || delta.get("node_delete").is_some() {
        return Err(invalid(
            "standalone node insert is unavailable for embedded/Library hosts",
        ));
    }
    if delta.get("topology").is_some() {
        return super::topology::validate_persisted(asset, delta);
    }
    if delta.get("schema_id").is_some() {
        return Err(invalid("unknown persistent Blueprint delta variant"));
    }
    let reference: SemanticRef = serde_json::from_value(
        delta
            .get("target")
            .or_else(|| delta.get("graph"))
            .cloned()
            .ok_or_else(|| invalid("persistent Blueprint target missing"))?,
    )
    .map_err(|error| invalid(error.to_string()))?;
    let definition = if let Some((owner, GraphTarget::Definition { definition, .. })) =
        parse_graph_target(&reference)
            .or_else(|| parse_node_target(&reference).map(|(owner, graph, _)| (owner, graph)))
    {
        if owner != asset.into_raw() {
            return Err(invalid("persistent Blueprint target owner differs"));
        }
        definition
    } else if let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
        &reference.identity
    {
        if *document != asset.into_raw() {
            return Err(invalid("persistent Blueprint member owner differs"));
        }
        path.as_str()
            .strip_prefix("behavior/")
            .and_then(|path| path.split('/').next())
            .and_then(|id| id.parse::<DefinitionId>().ok())
            .ok_or_else(|| invalid("complete persistent Blueprint member scope required"))?
    } else {
        return Err(invalid("complete persistent Blueprint scope required"));
    };
    validate_scoped_blueprint_delta(asset, definition, delta, true)?;
    let presentation = |value: &NodePresentation| -> Result<(), ProjectCommandError> {
        if value
            .position
            .iter()
            .chain(&value.size)
            .any(|v| !v.is_finite() || v.abs() > 10_000_000.)
            || value.size.iter().any(|v| *v <= 0.)
        {
            return Err(invalid("invalid persistent node presentation"));
        }
        Ok(())
    };
    if delta.get("moves").is_some() {
        let batch: MoveBatch =
            serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
        let mut moved = std::collections::BTreeSet::new();
        for movement in &batch.moves {
            if let Some(before) = &movement.before {
                presentation(before)?;
                if before.size != movement.after.size {
                    return Err(invalid("persistent move changes node size"));
                }
            }
            presentation(&movement.after)?;
            moved.insert(
                parse_node_target(&movement.target)
                    .ok_or_else(|| invalid("persistent move target invalid"))?
                    .2,
            );
        }
        let mut groups = std::collections::BTreeSet::new();
        if batch.groups.len() > DefinitionLimits::default().nodes {
            return Err(invalid("persistent group move budget exceeded"));
        }
        for movement in &batch.groups {
            let mut unchanged = movement.before.clone();
            unchanged.position = movement.after.position;
            if !groups.insert(movement.id)
                || movement.before.id != movement.id
                || movement.after.id != movement.id
                || unchanged != movement.after
                || movement.before.members.is_empty()
                || movement.before.members.iter().any(|id| !moved.contains(id))
                || movement
                    .before
                    .members
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != movement.before.members.len()
            {
                return Err(invalid("persistent group move shape differs"));
            }
            for group in [&movement.before, &movement.after] {
                presentation(&NodePresentation {
                    position: group.position,
                    size: group.size,
                })?;
            }
        }
        return Ok(());
    }
    if delta.get("member").is_some() {
        let member: MemberDelta =
            serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
        for fields in [&member.before, &member.after] {
            let member_name = match fields {
                MemberFields::Interface { name } => name,
                MemberFields::Variable {
                    name,
                    data_type,
                    default,
                } => {
                    if let Some(value) = default {
                        value
                            .validate_type(*data_type)
                            .map_err(|e| invalid(e.to_string()))?;
                    }
                    name
                }
            };
            if member_name.trim().is_empty() || member_name.len() > 1024 {
                return Err(invalid("invalid persistent Blueprint member name"));
            }
        }
        return Ok(());
    }
    let node: NodeDelta =
        serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
    match node.edit {
        FieldDelta::Title { .. } | FieldDelta::Enabled { .. } => {}
        FieldDelta::Presentation { before, after } => {
            if let Some(before) = &before {
                presentation(before)?;
            }
            let after = after
                .as_ref()
                .ok_or_else(|| invalid("persistent node move after missing"))?;
            presentation(after)?;
            if before
                .as_ref()
                .is_some_and(|before| before.size != after.size)
            {
                return Err(invalid("persistent node move size differs"));
            }
        }
        FieldDelta::Property { before, after } => {
            for property in [&before, &after] {
                let valid = match property {
                    NodeProperty::Float(v) => v.is_finite(),
                    NodeProperty::Duration(v) => std::time::Duration::try_from_secs_f64(*v).is_ok(),
                    NodeProperty::PrintString(v) => {
                        std::time::Duration::try_from_secs_f64(v.duration).is_ok()
                    }
                    NodeProperty::Color(values) => values.iter().all(|v| v.is_finite()),
                    NodeProperty::Vector(values) => values.iter().all(|v| v.is_finite()),
                    _ => true,
                };
                if !valid {
                    return Err(invalid("invalid persistent Blueprint scalar"));
                }
            }
        }
        FieldDelta::LibraryErrorMode {
            before,
            after,
            before_presentation,
            after_presentation,
        } => {
            let id = parse_node_target(&node.target)
                .ok_or_else(|| invalid("persistent library-mode target invalid"))?
                .2;
            for image in [before, after] {
                if image.id != id || image.template != NodeTemplate::LibraryCall {
                    return Err(invalid("persistent library-mode node identity differs"));
                }
                image.validate().map_err(|e| invalid(e.to_string()))?;
            }
            if let Some(value) = before_presentation {
                presentation(&value)?;
            }
            if let Some(value) = after_presentation {
                presentation(&value)?;
            }
        }
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct EmbeddedWorking {
    asset: AssetId,
    shell: Arc<dyn EmbeddedBlueprintHost>,
    pub(super) definitions: BTreeMap<DefinitionId, Arc<Working>>,
    references: Arc<Vec<ProjectDomainAssetReference>>,
    original: Arc<Vec<u8>>,
    upper_bound: usize,
}

pub fn open_embedded_blueprint_working_state(
    asset: AssetId,
    bytes: &[u8],
    definitions: Vec<BlueprintDefinition>,
    references: Vec<ProjectDomainAssetReference>,
    shell: Arc<dyn EmbeddedBlueprintHost>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    if definitions.is_empty() {
        return Ok(None);
    }
    if definitions.len() > DefinitionLimits::default().declarations || references.len() > 65536 {
        return Err(invalid("embedded definition/reference budget exceeded"));
    }
    shell.validate_locations(&definitions)?;
    count_encode();
    let canonical = shell.encode_with_definitions(&definitions);
    if canonical.len() > shell.max_document_bytes() || bytes.len() > shell.max_document_bytes() {
        return Err(invalid("embedded host byte budget exceeded"));
    }
    let mut indexed = BTreeMap::new();
    for definition in definitions {
        definition
            .validate(DefinitionLimits::default())
            .map_err(|error| invalid(error.to_string()))?;
        let id = definition.id;
        if indexed.contains_key(&id) {
            return Err(invalid("repeated embedded definition identity"));
        }
        let initial =
            serde_json::to_vec_pretty(&definition).map_err(|error| invalid(error.to_string()))?;
        let body = open(
            asset,
            &initial,
            Document::Definition(definition),
            Vec::new(),
            shell.schema(),
            None,
        )?;
        let body = body
            .as_any()
            .and_then(|body| body.downcast_ref::<Working>())
            .expect("definition factory")
            .clone();
        indexed.insert(id, Arc::new(body));
    }
    Ok(Some(Arc::new(EmbeddedWorking {
        asset,
        shell,
        definitions: indexed,
        references: Arc::new(references),
        original: Arc::new(bytes.to_vec()),
        upper_bound: canonical.len(),
    })))
}

impl EmbeddedWorking {
    fn locate(&self, reference: &SemanticRef) -> Option<DefinitionId> {
        if let Some((owner, GraphTarget::Definition { definition, .. })) =
            parse_graph_target(reference)
                .or_else(|| parse_node_target(reference).map(|(owner, graph, _)| (owner, graph)))
        {
            return (owner == self.asset.into_raw() && self.definitions.contains_key(&definition))
                .then_some(definition);
        }
        match declaration_target(self.asset, reference).ok()? {
            DeclarationTarget::Variable(definition, id) => self
                .definitions
                .get(&definition)?
                .variables
                .get(&id)
                .map(|_| definition),
            DeclarationTarget::Interface(definition, id) => self
                .definitions
                .get(&definition)?
                .interfaces
                .get(&id)
                .map(|_| definition),
        }
    }
}
impl ProjectDomainWorkingState for EmbeddedWorking {
    fn schema(&self) -> &str {
        self.shell.schema()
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
        self.upper_bound
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        self.references.as_ref()
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if asset != self.asset {
            return Err(invalid("embedded author owner differs"));
        }
        let Some(definition) = self.locate(&request.target) else {
            return Ok(false);
        };
        self.shell.validate_action(definition, request)?;
        self.definitions[&definition].is_noop_action(asset, revision, request, prepared)
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        let Some(definition) = self.locate(&request.target) else {
            return Ok(None);
        };
        if asset != self.asset {
            return Err(invalid("embedded author owner differs"));
        }
        if !self.shell.supports_action(request) {
            return Ok(None);
        }
        self.shell.validate_action(definition, request)?;
        self.definitions[&definition].prepare_action(asset, revision, request)
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let reference = delta
            .get("target")
            .or_else(|| delta.get("graph"))
            .ok_or_else(|| invalid("embedded delta target missing"))?;
        let reference = serde_json::from_value(reference.clone())
            .map_err(|error| invalid(error.to_string()))?;
        let definition = self
            .locate(&reference)
            .ok_or_else(|| invalid("embedded delta location differs"))?;
        validate_embedded_blueprint_delta(self.asset, definition, delta)?;
        self.shell.validate_delta(definition, delta)?;
        let before = &self.definitions[&definition];
        let next = before.transition(delta, reverse)?;
        let next = next
            .as_any()
            .and_then(|next| next.downcast_ref::<Working>())
            .expect("embedded transition")
            .clone();
        let adjusted = if next.encoded_upper_bound >= before.encoded_upper_bound {
            self.upper_bound
                .checked_add(next.encoded_upper_bound - before.encoded_upper_bound)
        } else {
            self.upper_bound
                .checked_sub(before.encoded_upper_bound - next.encoded_upper_bound)
        };
        let upper_bound = adjusted
            .filter(|bytes| *bytes <= self.shell.max_document_bytes())
            .ok_or_else(|| invalid("embedded host byte budget exceeded"))?;
        let mut state = self.clone();
        state.definitions.insert(definition, Arc::new(next));
        state.upper_bound = upper_bound;
        Ok(Arc::new(state))
    }
    fn encode(&self) -> Vec<u8> {
        if self.definitions.values().all(|body| body.is_original()) {
            return self.original.as_ref().clone();
        }
        count_encode();
        let definitions = self
            .definitions
            .values()
            .map(|state| {
                BlueprintWorkingDefinition {
                    state: state.clone(),
                }
                .materialize()
            })
            .collect::<Vec<_>>();
        self.shell.encode_with_definitions(&definitions)
    }
}
