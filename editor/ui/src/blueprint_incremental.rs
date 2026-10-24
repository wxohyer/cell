//! Session-owned immutable host shell for bounded embedded Blueprint edits.
use blueprint_definition::{AuthorValue, BlueprintDefinition, NodeProperty, PinType};
/// Read-only author DTOs shared by the owning host and its frontend projection.
pub use blueprint_definition::{BehaviorSource, DefinitionId, GraphId, NodeData};
use blueprint_editor::{EmbeddedBlueprintHost, GraphTarget, open_embedded_blueprint_working_state};
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference, ProjectDomainWorkingState, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticRef};
use db::AssetId;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn invalid(message: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}
/// This is a frozen validation index, never a mutable author copy. The generic
/// Project working state owns all accepted definition overlays and history.
struct Guard {
    asset: AssetId,
    definition: DefinitionId,
    targets: BTreeSet<SemanticRef>,
    nodes: BTreeSet<SemanticRef>,
    graphs: BTreeSet<SemanticRef>,
    variables: BTreeMap<SemanticRef, (PinType, bool)>,
    interfaces: BTreeSet<SemanticRef>,
    public_ui_imports: BTreeSet<blueprint_editor::ImportId>,
    numeric_literals: BTreeMap<SemanticRef, blueprint_definition::NodeTemplate>,
}
impl Guard {
    fn new(asset: AssetId, definition: &BlueprintDefinition) -> Self {
        let mut guard = Self {
            asset,
            definition: definition.id,
            targets: BTreeSet::new(),
            nodes: BTreeSet::new(),
            graphs: BTreeSet::new(),
            variables: BTreeMap::new(),
            interfaces: BTreeSet::new(),
            public_ui_imports: BTreeSet::new(),
            numeric_literals: BTreeMap::new(),
        };
        for graph in &definition.graphs {
            let target = GraphTarget::Definition {
                definition: definition.id,
                graph: graph.id,
            };
            guard.graphs.insert(blueprint_editor::graph_semantic_ref(
                asset.into_raw(),
                target,
            ));
            for node in &graph.data.nodes {
                guard.nodes.insert(blueprint_editor::node_semantic_ref(
                    asset.into_raw(),
                    target,
                    node.id,
                ));
                if matches!(
                    (node.template, &node.property),
                    (
                        blueprint_definition::NodeTemplate::Float,
                        NodeProperty::Float(_)
                    ) | (
                        blueprint_definition::NodeTemplate::Integer,
                        NodeProperty::Integer(_)
                    )
                ) {
                    guard.numeric_literals.insert(
                        blueprint_editor::node_semantic_ref(asset.into_raw(), target, node.id),
                        node.template,
                    );
                }
            }
        }
        for variable in &definition.variables {
            guard.variables.insert(
                blueprint_editor::behavior::member_ref(
                    asset.into_raw(),
                    definition.id,
                    "variables",
                    variable.id,
                ),
                (
                    variable.data_type,
                    matches!(variable.default, AuthorValue::Binding(_)),
                ),
            );
        }
        for interface in &definition.interfaces {
            guard
                .interfaces
                .insert(blueprint_editor::behavior::member_ref(
                    asset.into_raw(),
                    definition.id,
                    "interfaces",
                    interface.id,
                ));
        }
        guard.targets.extend(guard.graphs.iter().cloned());
        guard.targets.extend(guard.nodes.iter().cloned());
        guard.targets.extend(guard.variables.keys().cloned());
        guard.targets.extend(guard.interfaces.iter().cloned());
        guard
    }
    fn location(&self, definitions: &[BlueprintDefinition]) -> Result<(), ProjectCommandError> {
        if definitions.len() != 1 || definitions[0].id != self.definition {
            return Err(invalid(
                "embedded inline attachment path/definition changed",
            ));
        }
        Ok(())
    }
    fn target(
        &self,
        definition: DefinitionId,
        target: &SemanticRef,
    ) -> Result<(), ProjectCommandError> {
        if definition != self.definition || !self.targets.contains(target) {
            return Err(invalid(
                "embedded Blueprint target is outside its frozen attachment scope",
            ));
        }
        Ok(())
    }
    fn context(
        &self,
        context: Option<blueprint_definition::LibraryContextTarget>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(blueprint_definition::LibraryContextTarget::PublicInterface { import }) =
            context
            && !self.public_ui_imports.contains(&import)
        {
            return Err(invalid(
                "public library context requires a UI resource declaration",
            ));
        }
        Ok(())
    }
    fn action(
        &self,
        definition: DefinitionId,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        self.target(definition, &request.target)?;
        if blueprint_editor::function_library::is_context_request(request) {
            let value = request
                .arguments
                .get(&"blueprint.property_value".parse().unwrap())
                .ok_or_else(|| invalid("library context value missing"))?;
            self.context(blueprint_editor::function_library::parse_context_target(
                value,
            )?)?;
        }
        Ok(())
    }
    /// P1-only: titles are presentation metadata; fixed numeric literal
    /// templates retain their exact pins/type/purity and all Plot ABI inputs.
    fn supports_plot_scalar(&self, request: &SemanticActionRequest) -> bool {
        if request.operation.as_str() != "blueprint.property_set"
            || !self.nodes.contains(&request.target)
        {
            return false;
        }
        match request
            .arguments
            .get(&"blueprint.property_name".parse().unwrap())
        {
            Some(cell_semantics::SemanticValue::Text(property))
                if property == "blueprint.title" =>
            {
                true
            }
            Some(cell_semantics::SemanticValue::Text(property))
                if property == "blueprint.value" =>
            {
                self.numeric_literals.contains_key(&request.target)
            }
            _ => false,
        }
    }
    fn plot_scalar_delta(&self, delta: &Value) -> Result<(), ProjectCommandError> {
        let target: SemanticRef = serde_json::from_value(
            delta
                .get("target")
                .cloned()
                .ok_or_else(|| invalid("Plot scalar target missing"))?,
        )
        .map_err(invalid)?;
        let edit = delta
            .get("edit")
            .ok_or_else(|| invalid("Plot scalar edit missing"))?;
        match edit.get("field").and_then(Value::as_str) {
            Some("Title")
                if edit.get("before").is_some_and(Value::is_string)
                    && edit.get("after").is_some_and(Value::is_string) =>
            {
                Ok(())
            }
            Some("Property") => {
                let before: NodeProperty = serde_json::from_value(
                    edit.get("before")
                        .cloned()
                        .ok_or_else(|| invalid("Plot scalar before missing"))?,
                )
                .map_err(invalid)?;
                let after: NodeProperty = serde_json::from_value(
                    edit.get("after")
                        .cloned()
                        .ok_or_else(|| invalid("Plot scalar after missing"))?,
                )
                .map_err(invalid)?;
                if matches!(
                    (self.numeric_literals.get(&target), before, after),
                    (
                        Some(blueprint_definition::NodeTemplate::Float),
                        NodeProperty::Float(_),
                        NodeProperty::Float(_)
                    ) | (
                        Some(blueprint_definition::NodeTemplate::Integer),
                        NodeProperty::Integer(_),
                        NodeProperty::Integer(_)
                    )
                ) {
                    Ok(())
                } else {
                    Err(invalid(
                        "Plot scalar must retain its frozen Float/Integer template and type",
                    ))
                }
            }
            _ => Err(invalid(
                "Plot scalar cannot change enabled state, declarations, libraries, references or structure",
            )),
        }
    }
    fn delta(&self, definition: DefinitionId, delta: &Value) -> Result<(), ProjectCommandError> {
        let owner: AssetId = serde_json::from_value(
            delta
                .get("asset")
                .cloned()
                .ok_or_else(|| invalid("embedded delta owner missing"))?,
        )
        .map_err(invalid)?;
        if owner != self.asset {
            return Err(invalid("embedded delta owner differs"));
        }
        let target: SemanticRef = serde_json::from_value(
            delta
                .get("target")
                .or_else(|| delta.get("graph"))
                .cloned()
                .ok_or_else(|| invalid("embedded delta target missing"))?,
        )
        .map_err(invalid)?;
        self.target(definition, &target)?;
        if let Some(moves) = delta.get("moves") {
            if !self.graphs.contains(&target) {
                return Err(invalid("embedded move needs a complete frozen GraphRef"));
            }
            let moves = moves
                .as_array()
                .ok_or_else(|| invalid("embedded move list missing"))?;
            if moves.is_empty() || moves.len() > 4096 {
                return Err(invalid("embedded move budget exceeded"));
            }
            for moved in moves {
                let node: SemanticRef = serde_json::from_value(
                    moved
                        .get("target")
                        .cloned()
                        .ok_or_else(|| invalid("embedded move NodeRef missing"))?,
                )
                .map_err(invalid)?;
                if !self.nodes.contains(&node) {
                    return Err(invalid("embedded move node outside frozen attachment"));
                }
                let (_, graph, _) = blueprint_editor::parse_node_target(&node)
                    .ok_or_else(|| invalid("embedded move node identity invalid"))?;
                if blueprint_editor::graph_semantic_ref(self.asset.into_raw(), graph) != target {
                    return Err(invalid("embedded move crosses graph scope"));
                }
            }
        } else if let Some(edit) = delta.get("edit") {
            if !self.nodes.contains(&target) {
                return Err(invalid("embedded scalar needs a frozen NodeRef"));
            }
            match edit.get("field").and_then(Value::as_str) {
                // The shared Working reducer proves the exact LibraryCall
                // identity/contract is retained and only its mode/pins change.
                Some("Title" | "Enabled" | "Presentation" | "LibraryErrorMode") => {}
                Some("Property") => {
                    let before: NodeProperty = serde_json::from_value(
                        edit.get("before")
                            .cloned()
                            .ok_or_else(|| invalid("embedded property before missing"))?,
                    )
                    .map_err(invalid)?;
                    let after: NodeProperty = serde_json::from_value(
                        edit.get("after")
                            .cloned()
                            .ok_or_else(|| invalid("embedded property after missing"))?,
                    )
                    .map_err(invalid)?;
                    let literal = |property: &NodeProperty| {
                        matches!(
                            property,
                            NodeProperty::Float(_)
                                | NodeProperty::Integer(_)
                                | NodeProperty::Text(_)
                                | NodeProperty::Object(_)
                                | NodeProperty::Boolean(_)
                                | NodeProperty::Color(_)
                                | NodeProperty::Vector(_)
                                | NodeProperty::Duration(_)
                        )
                    };
                    // The shared inner Working validates every retained
                    // LibraryCall field and exact existing BindingId. This UI
                    // shell remains immutable: widget/slot/source/targets cannot
                    // be modified by this node-only delta.
                    let library = matches!(
                        (&before, &after),
                        (NodeProperty::LibraryCall(_), NodeProperty::LibraryCall(_))
                    );
                    if let (NodeProperty::LibraryCall(before), NodeProperty::LibraryCall(after)) =
                        (&before, &after)
                    {
                        self.context(before.context_target)?;
                        self.context(after.context_target)?;
                    }
                    if ((!literal(&before) || !literal(&after)) && !library)
                        || std::mem::discriminant(&before) != std::mem::discriminant(&after)
                    {
                        return Err(invalid(
                            "embedded scalar cannot change bindings, symbols, signatures or references",
                        ));
                    }
                }
                _ => return Err(invalid("unsupported embedded scalar delta field")),
            }
        } else if delta.get("member").is_some() {
            let before = delta
                .get("before")
                .ok_or_else(|| invalid("embedded member before missing"))?;
            let after = delta
                .get("after")
                .ok_or_else(|| invalid("embedded member after missing"))?;
            if let Some((ty, bound)) = self.variables.get(&target) {
                for fields in [before, after] {
                    if fields.get("kind").and_then(Value::as_str) != Some("Variable") {
                        return Err(invalid("embedded variable delta kind changed"));
                    }
                    let field_type: PinType = serde_json::from_value(
                        fields
                            .get("data_type")
                            .cloned()
                            .ok_or_else(|| invalid("embedded variable type missing"))?,
                    )
                    .map_err(invalid)?;
                    if field_type != *ty {
                        return Err(invalid(
                            "embedded variable type change needs complete host validation",
                        ));
                    }
                    if let Some(value) = fields.get("default").filter(|value| !value.is_null()) {
                        if *bound {
                            return Err(invalid("embedded bound default/slot capture is frozen"));
                        }
                        let value: AuthorValue =
                            serde_json::from_value(value.clone()).map_err(invalid)?;
                        if matches!(
                            value,
                            AuthorValue::Binding(_)
                                | AuthorValue::Array { .. }
                                | AuthorValue::Struct { .. }
                                | AuthorValue::Enum { .. }
                        ) {
                            return Err(invalid(
                                "embedded member cannot change references or nominal signatures",
                            ));
                        }
                        value.validate_type(*ty).map_err(invalid)?;
                    }
                }
            } else if self.interfaces.contains(&target) {
                if [before, after]
                    .iter()
                    .any(|fields| fields.get("kind").and_then(Value::as_str) != Some("Interface"))
                {
                    return Err(invalid(
                        "embedded interface signature change needs complete host validation",
                    ));
                }
            } else {
                return Err(invalid("embedded member outside frozen attachment"));
            }
        } else {
            return Err(invalid("unknown embedded Blueprint delta"));
        }
        Ok(())
    }
}
#[cfg(test)]
thread_local! { static HOST_CODECS:std::cell::Cell<(usize,usize)>=const { std::cell::Cell::new((0,0)) }; }
fn count_cold() {
    #[cfg(test)]
    HOST_CODECS.with(|c| {
        let (d, e) = c.get();
        c.set((d + 1, e));
    });
}
fn count_encode() {
    #[cfg(test)]
    HOST_CODECS.with(|c| {
        let (d, e) = c.get();
        c.set((d, e + 1));
    });
}

pub const UI_EMBEDDED_BLUEPRINT_SCHEMA: &str = "cell.ui.embedded-blueprint-working.v2";
struct UiShell {
    _validated_host: Arc<crate::layout_document::LayoutDocument>,
    guard: Guard,
    plot_safe_scalars: bool,
}
impl EmbeddedBlueprintHost for UiShell {
    fn schema(&self) -> &'static str {
        UI_EMBEDDED_BLUEPRINT_SCHEMA
    }
    fn max_document_bytes(&self) -> usize {
        crate::layout_document::LayoutBudget::default().max_bytes
    }
    fn validate_locations(
        &self,
        definitions: &[BlueprintDefinition],
    ) -> Result<(), ProjectCommandError> {
        self.guard.location(definitions)
    }
    fn supports_action(&self, request: &SemanticActionRequest) -> bool {
        // Legacy shells remain geometry-only. Only the P1 owning root opts in;
        // it always adds the capability-gated wrapper before persistence.
        self._validated_host.plot_curves.is_empty()
            || matches!(
                request.operation.as_str(),
                "blueprint.node_move" | "blueprint.nodes_move" | "blueprint.organize"
            )
            || (self.plot_safe_scalars && self.guard.supports_plot_scalar(request))
    }
    fn validate_action(
        &self,
        definition: DefinitionId,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        self.guard.action(definition, request)
    }
    fn validate_delta(
        &self,
        definition: DefinitionId,
        delta: &Value,
    ) -> Result<(), ProjectCommandError> {
        if !self._validated_host.plot_curves.is_empty() && delta.get("moves").is_none() {
            if !self.plot_safe_scalars {
                return Err(invalid(
                    "legacy Plot-bound embedded history requires a geometry-only delta",
                ));
            }
            self.guard.plot_scalar_delta(delta)?;
        }
        self.guard.delta(definition, delta)
    }
    fn encode_with_definitions(&self, definitions: &[BlueprintDefinition]) -> Vec<u8> {
        count_encode();
        self.guard
            .location(definitions)
            .expect("frozen inline UI location");
        crate::author_codec::encode_nodes_with_definition(
            &self._validated_host,
            self._validated_host.nodes.values(),
            self._validated_host.attachment.as_ref(),
            Some(&definitions[0]),
            self.max_document_bytes(),
        )
        .expect("validated immutable UI shell")
    }
}
/// The owning adapter supplied a fully decoded/built host and complete reference
/// list. ProjectSession authorizes that list and validates resolved relations cold.
pub(crate) fn open(
    asset: AssetId,
    bytes: &[u8],
    document: crate::layout_document::LayoutDocument,
    references: Vec<ProjectDomainAssetReference>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    open_mode(asset, bytes, Arc::new(document), references, false)
}
/// P1 owning-root-only initializer. Its scalar support is private: the outer
/// root must capability-gate the strict Plot wrapper and reject every legacy
/// unwrapped Plot non-geometry delta. `open` remains the strict P0 oracle.
pub(crate) fn open_shared(
    asset: AssetId,
    bytes: &[u8],
    document: Arc<crate::layout_document::LayoutDocument>,
    references: Vec<ProjectDomainAssetReference>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    open_mode(asset, bytes, document, references, true)
}
fn open_mode(
    asset: AssetId,
    bytes: &[u8],
    document: Arc<crate::layout_document::LayoutDocument>,
    references: Vec<ProjectDomainAssetReference>,
    plot_safe_scalars: bool,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    count_cold();
    // A Plot-bound UI may still accept geometry-only deltas. Its frozen shell
    // explicitly leaves contract-sensitive edits to the full owning reducer.
    let Some(definition) = document
        .attachment
        .as_ref()
        .and_then(|a| a.inline_definition())
        .cloned()
    else {
        return Ok(None);
    };
    blueprint_editor::behavior::validate_behavior_parts(
        &definition,
        &document.attachment.as_ref().unwrap().slot,
        &crate::behavior::UiBehaviorHost {
            asset: Some(asset),
            document: &document,
        },
    )?;
    let wire: Value = serde_json::from_slice(bytes).map_err(invalid)?;
    if wire.pointer("/attachment/source/definition").is_none() {
        return Err(invalid("inline UI attachment wire path missing"));
    }
    let mut guard = Guard::new(asset, &definition);
    guard.public_ui_imports = crate::behavior::library_binding_context(&document).public_ui_imports;
    let shell = Arc::new(UiShell {
        _validated_host: document,
        guard,
        plot_safe_scalars,
    });
    open_embedded_blueprint_working_state(asset, bytes, vec![definition], references, shell)
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use blueprint_definition::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::*;
    use cell_semantics::{SemanticName, SemanticRequestId, SemanticValue};
    use cell_storage::{AsyncStorage, MemoryStorage, OperationContext, StorageScheme, VirtualPath};
    use std::sync::atomic::{AtomicUsize, Ordering};
    type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
    fn name(key: &str) -> SemanticName {
        key.parse().unwrap()
    }
    struct ObservedAdapter {
        inner: Arc<dyn ProjectDomainAdapter>,
        full: Arc<AtomicUsize>,
    }
    impl ProjectDomainAdapter for ObservedAdapter {
        fn domain(&self) -> SemanticName {
            self.inner.domain()
        }
        fn supports(&self, kind: &db::AssetKind) -> bool {
            self.inner.supports(kind)
        }
        fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            self.inner.create_document(asset)
        }
        fn working_state_schema(&self) -> Option<&str> {
            self.inner.working_state_schema()
        }
        fn open_working_state(
            &self,
            asset: AssetId,
            bytes: &[u8],
        ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.open_working_state(asset, bytes)
        }
        fn validates_relations(&self) -> bool {
            self.inner.validates_relations()
        }
        fn validate_relations(
            &self,
            asset: AssetId,
            bytes: &[u8],
            sources: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.validate_relations(asset, bytes, sources)
        }
        fn referenced_assets(
            &self,
            bytes: &[u8],
        ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.referenced_assets(bytes)
        }
        fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.validate_document(bytes)
        }
        fn query_source_requirements(
            &self,
            asset: AssetId,
            bytes: &[u8],
            sources: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.query_source_requirements(asset, bytes, sources)
        }
        fn action_source_requirements(
            &self,
            asset: AssetId,
            bytes: &[u8],
            request: &SemanticActionRequest,
            sources: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner
                .action_source_requirements(asset, bytes, request, sources)
        }
        fn query_snapshot_with_project(
            &self,
            project: db::ProjectId,
            asset: AssetId,
            bytes: &[u8],
            revision: u64,
        ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner
                .query_snapshot_with_project(project, asset, bytes, revision)
        }
        fn query_snapshot_with_sources(
            &self,
            project: db::ProjectId,
            asset: AssetId,
            bytes: &[u8],
            revision: u64,
            sources: &ProjectDomainDescriptors,
        ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner
                .query_snapshot_with_sources(project, asset, bytes, revision, sources)
        }
        fn apply_action(
            &self,
            asset: AssetId,
            bytes: &[u8],
            revision: u64,
            request: &SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.apply_action(asset, bytes, revision, request)
        }
        fn apply_action_with_sources(
            &self,
            asset: AssetId,
            bytes: &[u8],
            revision: u64,
            request: &SemanticActionRequest,
            sources: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner
                .apply_action_with_sources(asset, bytes, revision, request, sources)
        }
    }
    fn definition(
        ids: &mut SequenceIdGenerator,
    ) -> (
        BlueprintDefinition,
        blueprint_editor::NodeId,
        VariableId,
        BindingId,
    ) {
        let mut def = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let node =
            blueprint_editor::NodeData::new(ids.generate(), blueprint_editor::NodeTemplate::Float);
        let id = node.id;
        let mut data = blueprint_editor::GraphData::default();
        data.push_node(node, [10., 20.]);
        def.graphs.push(blueprint_editor::GraphDefinition {
            id: graph,
            name: "Embedded".into(),
            locals: vec![],
            data,
        });
        def.main_event_graph = Some(graph);
        let variable = ids.generate();
        def.variables.push(VariableDeclaration {
            id: variable,
            name: "counter".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
        let binding = ids.generate();
        def.bindings.push(BindingDeclaration {
            id: binding,
            name: "Host".into(),
            kind: BindingKind::LocalTarget,
        });
        def.variables.push(VariableDeclaration {
            id: ids.generate(),
            name: "host".into(),
            data_type: PinType::Handle,
            default: AuthorValue::Binding(binding),
        });
        (def, id, variable, binding)
    }
    async fn session(
        asset: AssetId,
        kind: db::AssetKind,
        bytes: Vec<u8>,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> (Session, PrincipalContext) {
        let mut ids = SequenceIdGenerator::new(66_000_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Embedded acceptance");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind,
                path: db::AssetPath::new("Documents/Embedded.asset").unwrap(),
                display_name: "Embedded".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: adapter.domain().to_string(),
                revision: 0,
                dirty: false,
                bytes: bytes.into(),
            },
        );
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter).unwrap();
        (session, principal)
    }
    fn request(
        session: &Session,
        principal: &PrincipalContext,
        command: ProjectCommand,
    ) -> ProjectSessionEditRequest {
        ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Embedded edit".into(),
                merge_key: None,
                dry_run: false,
                command,
            },
        }
    }
    fn action(
        session: &Session,
        asset: AssetId,
        target: SemanticRef,
        op: &str,
        args: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate::<SemanticRequestId>(),
                target,
                operation: name(op),
                arguments: args,
                expected_revision: Some(session.state().working_copies[&asset].revision),
                dry_run: false,
            },
        }
    }
    async fn accept(
        session: &mut Session,
        principal: &PrincipalContext,
        command: ProjectCommand,
    ) -> ProjectSessionEditResult {
        let receipt = session
            .accept_in_session(&request(session, principal, command))
            .await;
        assert_eq!(
            receipt.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            receipt.diagnostics
        );
        receipt
    }
    fn host_only(mut value: Value, path: &str) -> Value {
        *value.pointer_mut(path).unwrap() = Value::Null;
        value
    }
    async fn exercise(prefab: bool) {
        let mut ids = SequenceIdGenerator::new(65_000_000);
        let asset: AssetId = ids.generate();
        let (def, node, variable, binding) = definition(&mut ids);
        let target = GraphTarget::Definition {
            definition: def.id,
            graph: def.graphs[0].id,
        };
        let (inner, kind, bytes, path) =
            host_fixture(asset, &mut ids, def.clone(), variable, binding, prefab);
        let original: Value = serde_json::from_slice(&bytes).unwrap();
        let full = Arc::new(AtomicUsize::new(0));
        let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(ObservedAdapter {
            inner,
            full: full.clone(),
        });
        let (mut session, principal) = session(asset, kind, bytes.clone(), adapter.clone()).await;
        let scalar = |s: &Session, value| {
            action(
                s,
                asset,
                blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
                "blueprint.property_set",
                BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (
                        name("blueprint.property_value"),
                        SemanticValue::Number(value),
                    ),
                ]),
            )
        };
        let warm = scalar(&session, 1.);
        accept(&mut session, &principal, warm).await;
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        HOST_CODECS.with(|c| c.set((0, 0)));
        full.store(0, Ordering::SeqCst);
        let head = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
        let old_head = session
            .storage()
            .read_async(&head, &OperationContext::default())
            .await
            .unwrap();
        let edit = scalar(&session, 2.);
        accept(&mut session, &principal, edit).await;
        let movement = action(
            &session,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
            "blueprint.node_move",
            BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(90.)),
                (name("blueprint.position_y"), SemanticValue::Number(50.)),
            ]),
        );
        accept(&mut session, &principal, movement).await;
        let member = action(
            &session,
            asset,
            blueprint_editor::behavior::member_ref(asset.into_raw(), def.id, "variables", variable),
            "behavior.variable_set",
            BTreeMap::from([(
                name("behavior.name"),
                SemanticValue::Text("counter-renamed".into()),
            )]),
        );
        accept(&mut session, &principal, member).await;
        for _ in 0..3 {
            accept(&mut session, &principal, ProjectCommand::Undo).await;
        }
        for _ in 0..3 {
            accept(&mut session, &principal, ProjectCommand::Redo).await;
        }
        let copy = &session.state().working_copies[&asset];
        let lease = blueprint_editor::project_working_graph(&copy.bytes, target)
            .expect("embedded typed graph projection");
        assert_eq!(lease.node(node).unwrap().property, NodeProperty::Float(2.));
        assert_eq!(lease.node_presentation(node).unwrap().position, [90., 50.]);
        assert!(
            !copy.bytes.is_materialized(),
            "GUI graph projection cannot encode the host"
        );
        session.flush_recovery().await.unwrap();

        assert_eq!(
            HOST_CODECS.with(|c| c.get()),
            (0, 0),
            "warm shell never opens or encodes the whole host"
        );
        assert_eq!(
            full.load(Ordering::SeqCst),
            0,
            "warm real adapter never invokes a full codec/validation/snapshot"
        );
        assert!(
            !session.state().working_copies[&asset]
                .bytes
                .is_materialized()
        );
        assert_eq!(
            session
                .storage()
                .read_async(&head, &OperationContext::default())
                .await
                .unwrap(),
            old_head
        );
        let candidates = session.recovery_candidates().await.unwrap();
        assert!(!candidates.is_empty());
        let paths = candidates[0].paths.clone();
        let expected_cursor = session.edit_cursor();
        let mut restored = ProjectResourceSession::open(
            session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(67_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        restored.register_domain_adapter(adapter.clone()).unwrap();
        restored
            .restore_recovery_segments(&principal, &paths)
            .await
            .unwrap();
        assert_eq!(restored.edit_cursor().seq, expected_cursor.seq);
        let restored_value: Value =
            serde_json::from_slice(&restored.state().working_copies[&asset].bytes).unwrap();
        assert_eq!(
            host_only(restored_value.clone(), path),
            host_only(original.clone(), path),
            "all host widgets/entities/settings/slot/bindings remain exact"
        );
        let after: BlueprintDefinition =
            serde_json::from_value(restored_value.pointer(path).unwrap().clone()).unwrap();
        assert_eq!(
            after.graphs[0].data.nodes[0].property,
            NodeProperty::Float(2.)
        );
        assert_eq!(
            after.graphs[0].data.presentation.nodes[&node].position,
            [90., 50.]
        );
        assert_eq!(after.variables[0].name, "counter-renamed");
        let save = request(&restored, &principal, ProjectCommand::SaveAll);
        let saved = restored
            .save_all_in_session(&save.command, save.expected)
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        let saved_bytes = restored.state().working_copies[&asset]
            .bytes
            .as_ref()
            .clone();
        if let Ok(root) = std::env::var("CELL_BLUEPRINT_ACCEPTANCE_DIR") {
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                std::path::Path::new(&root).join(format!("{}-embedded.json", adapter.domain())),
                &saved_bytes,
            )
            .unwrap();
        }
        // Save keeps accepted edit history in this session. Reopen restores the
        // published body; it does not fabricate a new persisted Undo stack.
        accept(&mut restored, &principal, ProjectCommand::Undo).await;
        let undone: Value =
            serde_json::from_slice(&restored.state().working_copies[&asset].bytes).unwrap();
        assert_eq!(host_only(undone, path), host_only(original.clone(), path));
        accept(&mut restored, &principal, ProjectCommand::Redo).await;
        assert_eq!(
            restored.state().working_copies[&asset].bytes.as_ref(),
            &saved_bytes
        );
        let mut reopened = ProjectResourceSession::open(
            restored.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(68_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(adapter).unwrap();
        assert_eq!(
            reopened.state().working_copies[&asset].bytes.as_ref(),
            &saved_bytes
        );
        assert!(!reopened.state().working_copies[&asset].dirty);
    }
    fn host_fixture(
        asset: AssetId,
        _ids: &mut SequenceIdGenerator,
        def: BlueprintDefinition,
        variable: VariableId,
        binding: BindingId,
        _prefab: bool,
    ) -> (
        Arc<dyn ProjectDomainAdapter>,
        db::AssetKind,
        Vec<u8>,
        &'static str,
    ) {
        let adapter = crate::UiProjectAdapter::new();
        let bytes = adapter.create_document(asset).unwrap();
        let mut document = adapter.decode_layout(&bytes).unwrap();
        document.title = "Frozen UI title".into();
        document.nodes.get_mut(&document.root).unwrap().name = "Frozen root".into();
        let mut slot = blueprint_definition::BehaviorSlot::default();
        slot.initial_values
            .insert(variable, AuthorValue::Number(7.));
        slot.targets.insert(
            binding,
            crate::behavior::UiBehaviorTarget::Widget {
                node: document.root,
            },
        );
        document.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
            SystemIdGenerator.generate(),
            blueprint_definition::EmbeddedBehavior {
                definition: def,
                slot,
            },
        ));
        let bytes = adapter.encode_layout(&document).unwrap();
        (
            Arc::new(adapter),
            db::AssetKind::Custom("ui".into()),
            bytes,
            "/attachment/source/definition",
        )
    }
    #[test]
    #[ignore = "requires CELL_PARABOLA_COMPACTION_QA_FILE pointing to a backed-up real lesson"]
    fn real_parabola_plot_bound_moves_organize_and_inverse_keep_host_exact() {
        let path = std::env::var("CELL_PARABOLA_COMPACTION_QA_FILE").unwrap();
        let bytes = std::fs::read(path).unwrap();
        let adapter = crate::UiProjectAdapter::new();
        let document = adapter.decode_layout(&bytes).unwrap();
        assert!(
            !document.plot_curves.is_empty(),
            "must exercise the Plot owning contract"
        );
        let mut ids = SequenceIdGenerator::new(97_380_000);
        let asset = ids.generate();
        let definition = document
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let graph = definition
            .graphs
            .iter()
            .find(|graph| graph.data.nodes.len() > 1 && graph.data.presentation.groups.is_empty())
            .expect("lesson contains a graph without collapsed groups");
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: graph.id,
        };
        let state = adapter
            .open_working_state(asset, &bytes)
            .unwrap()
            .expect("Plot UI opens typed shell");
        let operation = blueprint_editor::organization::OrganizationOperation::AutoArrange {
            nodes: vec![],
            axis: blueprint_editor::organization::OrganizationAxis::Horizontal,
            spacing: [300., 80.],
        };
        let mut request = SemanticActionRequest {
            request_id: ids.generate(),
            target: blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
            operation: name("blueprint.organize"),
            arguments: BTreeMap::from([(
                name("blueprint.organization"),
                SemanticValue::Text(serde_json::to_string(&operation).unwrap()),
            )]),
            expected_revision: Some(0),
            dry_run: false,
        };
        let edit = state
            .prepare_action(asset, 0, &request)
            .unwrap()
            .expect("real organize uses typed delta");
        let history = serde_json::to_string(&edit.diff).unwrap();
        assert!(!history.contains("attachment_record"));
        assert!(!history.contains("graph_record"));
        assert!(history.len() < bytes.len());
        let next = state.transition(&edit.delta, false).unwrap();
        let undone = next.transition(&edit.delta, true).unwrap();
        assert_eq!(undone.encode(), bytes);
        let redone = undone.transition(&edit.delta, false).unwrap();
        assert_eq!(redone.encode(), next.encode());
        let reopened = adapter
            .open_working_state(asset, &next.encode())
            .unwrap()
            .unwrap();
        let reverted = reopened.transition(&edit.delta, true).unwrap();
        assert_eq!(adapter.decode_layout(&reverted.encode()).unwrap(), document);
        // Numeric edits must still select the full owning reducer for Plot-bound UI.
        request.target =
            blueprint_editor::node_semantic_ref(asset.into_raw(), target, graph.data.nodes[0].id);
        request.operation = name("blueprint.property_set");
        request.arguments = BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.enabled".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Bool(false)),
        ]);
        assert!(state.prepare_action(asset, 0, &request).unwrap().is_none());
    }

    #[test]
    fn real_ui_embedded_accept_undo_recovery_save_reopen_uses_zero_warm_host_codecs() {
        pollster::block_on(exercise(false));
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
    fn fixture() -> (Guard, SemanticRef, SemanticRef, PinType) {
        let mut ids = SequenceIdGenerator::new(63_000_000);
        let asset: AssetId = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let node =
            blueprint_editor::NodeData::new(ids.generate(), blueprint_editor::NodeTemplate::Float);
        let node_id = node.id;
        let mut data = blueprint_editor::GraphData::default();
        data.push_node(node, [0., 0.]);
        definition.graphs.push(blueprint_editor::GraphDefinition {
            id: graph,
            name: "Scope".into(),
            locals: vec![],
            data,
        });
        let variable = ids.generate();
        definition
            .variables
            .push(blueprint_definition::VariableDeclaration {
                id: variable,
                name: "value".into(),
                data_type: PinType::Number,
                default: AuthorValue::Number(0.),
            });
        let node = blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            node_id,
        );
        let member = blueprint_editor::behavior::member_ref(
            asset.into_raw(),
            definition.id,
            "variables",
            variable,
        );
        (
            Guard::new(asset, &definition),
            node,
            member,
            PinType::Number,
        )
    }
    #[test]
    fn guard_rejects_foreign_graph_and_definition_scope() {
        let (guard, node, _, _) = fixture();
        assert!(guard.target(guard.definition, &node).is_ok());
        assert!(guard.target(SystemIdGenerator.generate(), &node).is_err());
        let (_, target, id) = blueprint_editor::parse_node_target(&node).unwrap();
        let foreign = blueprint_editor::node_semantic_ref(
            SystemIdGenerator.generate::<AssetId>().into_raw(),
            target,
            id,
        );
        assert!(guard.target(guard.definition, &foreign).is_err());
    }
    #[test]
    fn guard_member_delta_cannot_mutate_signature_or_capture_a_new_binding() {
        let (guard, _, member, ty) = fixture();
        let mut delta = serde_json::json!({"schema_version":1,"asset":guard.asset,"target":member,"member":"variable","before":{"kind":"Variable","name":"value","data_type":ty,"default":AuthorValue::Number(0.)},"after":{"kind":"Variable","name":"renamed","data_type":ty,"default":AuthorValue::Number(1.)}});
        assert!(guard.delta(guard.definition, &delta).is_ok());
        delta["after"]["data_type"] = serde_json::to_value(PinType::Integer).unwrap();
        assert!(guard.delta(guard.definition, &delta).is_err());
        delta["after"]["data_type"] = serde_json::to_value(ty).unwrap();
        delta["after"]["default"] =
            serde_json::to_value(AuthorValue::Binding(SystemIdGenerator.generate())).unwrap();
        assert!(guard.delta(guard.definition, &delta).is_err());
        delta["asset"] = serde_json::to_value(SystemIdGenerator.generate::<AssetId>()).unwrap();
        assert!(guard.delta(guard.definition, &delta).is_err());
    }
}
