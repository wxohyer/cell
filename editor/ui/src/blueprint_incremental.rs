//! UI component schema and observation at explicit embedded-body boundaries.
pub use blueprint_definition::{BehaviorSource, DefinitionId, GraphId, NodeData};
#[cfg(test)]
thread_local! { static HOST_CODECS:std::cell::Cell<(usize,usize)>=const { std::cell::Cell::new((0,0)) }; }
#[cfg(test)]
pub(crate) fn reset_host_codecs_for_test() {
    HOST_CODECS.with(|value| value.set((0, 0)));
}
#[cfg(test)]
pub(crate) fn host_codecs_for_test() -> (usize, usize) {
    HOST_CODECS.with(std::cell::Cell::get)
}
pub(crate) fn count_cold() {
    #[cfg(test)]
    HOST_CODECS.with(|c| {
        let (d, e) = c.get();
        c.set((d + 1, e));
    });
}
pub(crate) fn count_encode() {
    #[cfg(test)]
    HOST_CODECS.with(|c| {
        let (d, e) = c.get();
        c.set((d, e + 1));
    });
}

pub const UI_EMBEDDED_BLUEPRINT_SCHEMA: &str = "cell.ui.embedded-blueprint-working.v1";

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
mod plot_fixture {
    use super::*;
    use blueprint_editor::GraphTarget;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
    use std::collections::BTreeMap;
    fn name(s: &str) -> SemanticName {
        s.parse().unwrap()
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
}

#[cfg(test)]
mod old_scope_oracle {
    use super::*;
    use blueprint_definition::{AuthorValue, BlueprintDefinition, NodeProperty, PinType};
    use blueprint_editor::GraphTarget;
    use cell_project::{ProjectCommandError, ProjectErrorCode};
    use cell_semantics::{SemanticActionRequest, SemanticRef};
    use db::AssetId;
    use serde_json::Value;
    use std::collections::{BTreeMap, BTreeSet};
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
                    .get("blueprint.property_value")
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
            match request.arguments.get("blueprint.property_name") {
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
        fn delta(
            &self,
            definition: DefinitionId,
            delta: &Value,
        ) -> Result<(), ProjectCommandError> {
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
                    if blueprint_editor::graph_semantic_ref(self.asset.into_raw(), graph) != target
                    {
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
                        if let (
                            NodeProperty::LibraryCall(before),
                            NodeProperty::LibraryCall(after),
                        ) = (&before, &after)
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
                        if let Some(value) = fields.get("default").filter(|value| !value.is_null())
                        {
                            if *bound {
                                return Err(invalid(
                                    "embedded bound default/slot capture is frozen",
                                ));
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
                    if [before, after].iter().any(|fields| {
                        fields.get("kind").and_then(Value::as_str) != Some("Interface")
                    }) {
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
    mod scope_tests {
        use super::*;
        use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
        fn fixture() -> (Guard, SemanticRef, SemanticRef, PinType) {
            let mut ids = SequenceIdGenerator::new(63_000_000);
            let asset: AssetId = ids.generate();
            let mut definition = BlueprintDefinition::new(ids.generate());
            let graph = ids.generate();
            let node = blueprint_editor::NodeData::new(
                ids.generate(),
                blueprint_editor::NodeTemplate::Float,
            );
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
}
