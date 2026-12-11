//! Session-owned immutable host shell for bounded embedded Blueprint edits.
use blueprint_definition::{AuthorValue, BlueprintDefinition, DefinitionId, NodeProperty, PinType};
use blueprint_editor::{EmbeddedBlueprintHost, GraphTarget, open_embedded_blueprint_working_state};
use cell_project::{ProjectCommandError, ProjectDomainWorkingState, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticRef};
use db::AssetId;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[path = "spatial_working.rs"]
pub(crate) mod spatial_working;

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
    library_contexts: BTreeMap<SemanticRef, blueprint_definition::ObjectKind>,
    binding_kinds: BTreeMap<blueprint_definition::BindingId, blueprint_definition::ObjectKind>,
    is_prefab: bool,
}
impl Guard {
    fn new(
        asset: AssetId,
        definition: &BlueprintDefinition,
        binding_kinds: BTreeMap<blueprint_definition::BindingId, blueprint_definition::ObjectKind>,
        is_prefab: bool,
    ) -> Self {
        let mut guard = Self {
            asset,
            definition: definition.id,
            targets: BTreeSet::new(),
            nodes: BTreeSet::new(),
            graphs: BTreeSet::new(),
            variables: BTreeMap::new(),
            interfaces: BTreeSet::new(),
            public_ui_imports: BTreeSet::new(),
            library_contexts: BTreeMap::new(),
            binding_kinds,
            is_prefab,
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
                if let NodeProperty::LibraryCall(call) = &node.property
                    && let Ok((_, spec, _)) = definition.library_callable(call)
                    && let Some(expected) = spec
                        .host_context
                        .and_then(|context| context.bound_object_kind())
                {
                    guard.library_contexts.insert(
                        blueprint_editor::node_semantic_ref(asset.into_raw(), target, node.id),
                        expected,
                    );
                }
                guard.nodes.insert(blueprint_editor::node_semantic_ref(
                    asset.into_raw(),
                    target,
                    node.id,
                ));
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
    fn context(
        &self,
        reference: &SemanticRef,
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
        if let Some(expected) = self.library_contexts.get(reference) {
            if *expected == blueprint_definition::ObjectKind::Animator && self.is_prefab {
                return Err(invalid(
                    "Animator library context requires a Scene endpoint",
                ));
            }
            if let Some(blueprint_definition::LibraryContextTarget::Binding { binding }) = context {
                match self.binding_kinds.get(&binding) {
                    Some(actual) if actual != expected => {
                        return Err(invalid("library context target category differs"));
                    }
                    None if *expected == blueprint_definition::ObjectKind::Animator => {
                        return Err(invalid(
                            "Animator context requires a bound owner-local target",
                        ));
                    }
                    _ => {}
                }
            }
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
                .get("blueprint.property_value")
                .ok_or_else(|| invalid("library context value missing"))?;
            self.context(
                &request.target,
                blueprint_editor::function_library::parse_context_target(value)?,
            )?;
        }
        Ok(())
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
                    if let (NodeProperty::LibraryCall(before), NodeProperty::LibraryCall(after)) =
                        (&before, &after)
                    {
                        self.context(&target, before.context_target)?;
                        self.context(&target, after.context_target)?;
                    } else if !literal(&before)
                        || !literal(&after)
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

pub const SCENE_EMBEDDED_BLUEPRINT_SCHEMA: &str = "cell.scene.embedded-blueprint-working.v1";
pub const PREFAB_EMBEDDED_BLUEPRINT_SCHEMA: &str = "cell.prefab.embedded-blueprint-working.v1";
#[derive(Clone)]
enum HostDocument {
    Scene(cell_3d::document::SceneDocument),
    Prefab(cell_3d::document::PrefabDocument),
}
impl HostDocument {
    fn scene(&self) -> &cell_3d::document::SceneDocument {
        match self {
            Self::Scene(scene) => scene,
            Self::Prefab(prefab) => &prefab.scene,
        }
    }
    fn scene_mut(&mut self) -> &mut cell_3d::document::SceneDocument {
        match self {
            Self::Scene(scene) => scene,
            Self::Prefab(prefab) => &mut prefab.scene,
        }
    }
    fn prefab(&self) -> bool {
        matches!(self, Self::Prefab(_))
    }
    fn path(&self) -> &'static str {
        if self.prefab() {
            "/scene/attachment/source/definition"
        } else {
            "/attachment/source/definition"
        }
    }
    fn schema(&self) -> &'static str {
        if self.prefab() {
            PREFAB_EMBEDDED_BLUEPRINT_SCHEMA
        } else {
            SCENE_EMBEDDED_BLUEPRINT_SCHEMA
        }
    }
}
struct SceneShell {
    validated_host: Arc<HostDocument>,
    wire: Value,
    guard: Guard,
}
impl EmbeddedBlueprintHost for SceneShell {
    fn schema(&self) -> &'static str {
        self.validated_host.schema()
    }
    fn max_document_bytes(&self) -> usize {
        64 * 1024 * 1024
    }
    fn validate_locations(
        &self,
        definitions: &[BlueprintDefinition],
    ) -> Result<(), ProjectCommandError> {
        self.guard.location(definitions)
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
        self.guard.delta(definition, delta)
    }
    fn encode_with_definitions(&self, definitions: &[BlueprintDefinition]) -> Vec<u8> {
        count_encode();
        self.guard
            .location(definitions)
            .expect("frozen inline Scene/Prefab location");
        let mut wire = self.wire.clone();
        *wire
            .pointer_mut(self.validated_host.path())
            .expect("cold-validated inline Scene/Prefab path") =
            serde_json::to_value(&definitions[0]).expect("validated embedded definition");
        serde_json::to_vec_pretty(&wire).expect("validated immutable Scene/Prefab shell")
    }
}
fn open_host_embedded(
    asset: AssetId,
    bytes: &[u8],
    document: Arc<HostDocument>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    count_cold();
    let scene = document.scene();
    let Some(definition) = scene
        .attachment
        .as_ref()
        .and_then(|a| a.inline_definition())
        .cloned()
    else {
        return Ok(None);
    };
    crate::behavior::validate_host(Some(asset), scene, document.prefab())?;
    let references = crate::discovery::referenced_assets(scene);
    let wire: Value = serde_json::from_slice(bytes).map_err(invalid)?;
    if wire.pointer(document.path()).is_none() {
        return Err(invalid("inline Scene/Prefab attachment wire path missing"));
    }
    let kinds = crate::library_binding_context(scene, document.prefab())?;
    let mut guard = Guard::new(asset, &definition, kinds.bindings, document.prefab());
    guard.public_ui_imports = kinds.public_ui_imports;
    let shell = Arc::new(SceneShell {
        validated_host: document,
        wire,
        guard,
    });
    open_embedded_blueprint_working_state(asset, bytes, vec![definition], references, shell)
}
pub(crate) fn open_scene(
    asset: AssetId,
    bytes: &[u8],
    document: cell_3d::document::SceneDocument,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    spatial_working::open(asset, bytes, HostDocument::Scene(document))
}
pub(crate) fn open_prefab(
    asset: AssetId,
    bytes: &[u8],
    document: cell_3d::document::PrefabDocument,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    spatial_working::open(asset, bytes, HostDocument::Prefab(document))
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
            Guard::new(asset, &definition, BTreeMap::new(), false),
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
