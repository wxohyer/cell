//! Connected creation stages the node and any replacement in one declaration batch.
use super::*;
use crate::author_commands::NODE_CREATE_VARIABLE_ARGUMENT;
use crate::program_adapter::incremental::node_insert::NodeCreateBirth;

impl BlueprintWorkingDefinition {
    // Bound reads replace one occupied data input. Execution inputs can have
    // several incoming wires, and promotion and literal entry require vacancy.
    pub(super) fn stage_variable_replacement(
        &self,
        request: &SemanticActionRequest,
        target: GraphTarget,
        plan: &mut Builder<'_>,
    ) -> Result<(), ProjectCommandError> {
        if !request
            .arguments
            .contains_key(NODE_CREATE_VARIABLE_ARGUMENT)
        {
            return Ok(());
        }
        let SemanticValue::Reference(reference) = argument(request, "blueprint.connect_pin")?
        else {
            return Err(invalid("complete source pin reference required"));
        };
        let (node, pin, source) = self.state.resolve_wire_pin(reference, target)?;
        if source.direction != PinDirection::Input || source.data_type == PinType::Flow {
            return Ok(());
        }
        let GraphTarget::Definition { graph, .. } = target;
        let wires = self
            .state
            .wires
            .as_ref()
            .expect("indexed wires")
            .graph(graph);
        if let Some(old) = wires.incoming.get(&(node, pin)) {
            for (edge, _) in old.edges.iter() {
                if let Some(id) = wires.edge_route.get(edge) {
                    plan.remove(DeclKey::Route(graph, *id))?;
                }
                plan.remove(DeclKey::Wire(
                    graph,
                    edge.from_node,
                    edge.from_pin,
                    edge.to_node,
                    edge.to_pin,
                ))?;
            }
        }
        Ok(())
    }

    pub(super) fn connected_candidate(
        &self,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
        plan: &mut Builder<'_>,
    ) -> Result<(GraphTarget, GraphData), ProjectCommandError> {
        let owner = self.asset().into_raw();
        let (_, target) = parse_graph_target(&request.target)
            .filter(|(document, _)| *document == owner)
            .ok_or_else(|| invalid("complete current graph reference required"))?;
        let SemanticValue::Reference(reference) = argument(request, "blueprint.connect_pin")?
        else {
            return Err(invalid("complete source pin reference required"));
        };
        let (existing, pin, source) = self.state.resolve_wire_pin(reference, target)?;
        let input = source.direction == PinDirection::Input;
        let birth = NodeCreateBirth::from_context(context);
        let mut create = request.clone();
        let template = self
            .state
            .base
            .registry
            .find_kind(
                &argument_text(request, "blueprint.node_kind")?
                    .parse()
                    .map_err(|_| invalid("invalid node kind"))?,
            )
            .ok_or_else(|| invalid("unknown template"))?
            .template;
        if matches!(
            template,
            NodeTemplate::GetVariable | NodeTemplate::SetVariable
        ) && !create.arguments.contains_key(NODE_CREATE_VARIABLE_ARGUMENT)
        {
            if input != (template == NodeTemplate::GetVariable)
                || !matches!(
                    source.data_type,
                    PinType::Boolean
                        | PinType::Integer
                        | PinType::Number
                        | PinType::String
                        | PinType::Text
                        | PinType::Name
                        | PinType::Color
                        | PinType::Vector
                        | PinType::Object
                )
            {
                return Err(invalid("unsupported variable promotion"));
            }
            let names: BTreeSet<_> = self.variables_iter().map(|v| v.name.as_str()).collect();
            let label = (1..=names.len() + 1)
                .map(|i| format!("Variable{i}"))
                .find(|label| !names.contains(label.as_str()))
                .ok_or_else(|| invalid("variable name exhausted"))?;
            let mut declaration = request.clone();
            declaration.operation = name("behavior.variable_create");
            declaration.target = behavior::definition_ref(owner, self.id());
            declaration.arguments = BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text(label)),
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(source.data_type),
                ),
            ]);
            let behavior::AppendedDeclaration::Variable(variable) =
                behavior::appended_declaration(self.state.schema_source(), &declaration)?
            else {
                return Err(invalid("expected variable declaration"));
            };
            let id = variable.id;
            plan.append(DeclKey::Variable(id), DeclValue::Variable(variable))?;
            create.arguments.insert(
                name(NODE_CREATE_VARIABLE_ARGUMENT),
                SemanticValue::Reference(Box::new(behavior::member_ref(
                    owner,
                    self.id(),
                    "variables",
                    id,
                ))),
            );
        }
        let (mut node, presentation) =
            plan.working
                .planned_node_insert(target, &create, &birth)?
                .ok_or_else(|| invalid("template unavailable for connected creation"))?;
        if create.arguments.contains_key("blueprint.initial_value") {
            let text = argument_text(request, "blueprint.initial_value")?;
            if !input || text.len() > 4096 {
                return Err(invalid("invalid input literal"));
            }
            node.property = match node.template {
                NodeTemplate::Float => NodeProperty::Float(
                    text.parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| invalid("invalid number"))?,
                ),
                NodeTemplate::Integer => {
                    NodeProperty::Integer(text.parse().map_err(|_| invalid("invalid integer"))?)
                }
                NodeTemplate::Boolean => {
                    NodeProperty::Boolean(text.parse().map_err(|_| invalid("invalid boolean"))?)
                }
                NodeTemplate::String => NodeProperty::Text(text.to_owned()),
                _ => return Err(invalid("expected a constant template")),
            };
        }
        let requested = request
            .arguments
            .contains_key("blueprint.new_pin")
            .then(|| argument_text(request, "blueprint.new_pin"))
            .transpose()?;
        let slot = (0..node.pin_count())
            .find(|&i| {
                node.pin(i).is_some_and(|candidate| {
                    if requested.is_some_and(|key| candidate.id != key) {
                        return false;
                    }
                    candidate.direction != source.direction && {
                        let (to, from) = if input {
                            (source, candidate)
                        } else {
                            (candidate, source)
                        };
                        self.state
                            .schema_source()
                            .pin_types_compatible(to.data_type, from.data_type)
                    }
                })
            })
            .ok_or_else(|| invalid("no compatible pin"))?;
        let new = (node.id, node.pins[slot]);
        let old = (existing, pin);
        let ((from_node, from_pin), (to_node, to_pin)) =
            if input { (new, old) } else { (old, new) };
        let mut data = GraphData::default();
        data.connections.push(ConnectionData {
            from_node,
            from_pin,
            to_node,
            to_pin,
        });
        if let Some(row) = presentation {
            data.presentation.nodes.insert(node.id, row);
        }
        data.nodes.push(node);
        Ok((target, data))
    }
}
