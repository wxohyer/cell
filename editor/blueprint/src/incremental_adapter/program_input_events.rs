//! Keyboard and mouse handlers use the same retained declaration records as
//! other behavior entries. A standalone Program owns the rows and Slot.
use super::*;
use crate::{
    BlueprintInput, BlueprintInputEvent, BlueprintInputModifiers,
    author_commands::KEY_EVENT_MODIFIER_ARGUMENTS,
};
use cell_project::ProjectDomainPrepareContext;
use cell_semantics::{SemanticSnapshot, diff_complete_snapshots};

pub(crate) fn validate_program_declaration_delta(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    decode(asset, value)?.validate_program_rows()
}

impl Payload {
    // Program has indexed event, handler and node rows. Header-backed
    // declarations are reduced by the owning Definition component.
    fn validate_program_rows(&self) -> Result<(), ProjectCommandError> {
        if self.edits.is_empty()
            || self.edits.iter().any(|edit| {
                !matches!(
                    edit.key,
                    DeclKey::MainEventGraph
                        | DeclKey::Event(_)
                        | DeclKey::Handler(_)
                        | DeclKey::Node(..)
                )
            })
        {
            return Err(invalid("unsupported standalone Blueprint declaration rows"));
        }
        Ok(())
    }
}

fn check_event_pair(
    event: &EventDeclaration,
    handler: &EventHandlerDeclaration,
) -> Result<BlueprintInputEvent, ProjectCommandError> {
    BlueprintInputEvent::from_declarations(handler, event)
        .ok_or_else(|| invalid("incompatible input event and handler contracts"))
}

fn rebound_rows(
    old_event: &EventDeclaration,
    old_handler: &EventHandlerDeclaration,
    previous: BlueprintInputEvent,
    binding: BlueprintInputEvent,
) -> (EventDeclaration, EventHandlerDeclaration) {
    let mut event = old_event.clone();
    let mut handler = old_handler.clone();
    handler.host_event = binding.host_event();
    event.host_event = Some(handler.host_event.clone());
    if event.name == previous.label() {
        event.name = binding.label();
    }
    (event, handler)
}

impl Working {
    pub(in super::super) fn program_input_event_upper(
        &self,
        wire: u64,
        declared_rows: Option<&serde_json::Value>,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let (stage, retained) = self.declaration_paths_upper(3, 2, 1, 0)?;
        let scan = (self.current_members.handlers_len() + self.interfaces.len() + 1) as u64;
        let shape = if let Some(rows) = declared_rows {
            crate::BlueprintDefinitionWitnessShape::from_value(rows)?
        } else {
            // At most one entry with its presentation and flow Pin, plus
            // the event, handler and optional existing main graph selector.
            crate::BlueprintDefinitionWitnessShape {
                records: 8,
                objects: 32,
                fields: 128,
                arrays: 20,
                items: 24,
                strings: 128,
                compact_bytes: 12 * 1024,
            }
        };
        let payload = shape.upper()?;
        let stage_bytes = cost_math::sum(&[stage, payload.staged_bytes, wire])?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: cost_math::sum(&[
                stage_bytes,
                payload.work_units,
                cost_math::mul(scan, 512)?,
            ])?,
            staged_bytes: stage_bytes,
            resident_bytes: cost_math::sum(&[stage.max(retained), payload.resident_bytes, wire])?,
        })
    }

    pub(in super::super) fn prepare_program_input_event(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&ProjectDomainPrepareContext>,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<ProjectDomainDeltaResult, ProjectCommandError> {
        let Document::Program(program) = &self.base.document else {
            return Err(invalid(
                "keyboard and mouse events require standalone Blueprint",
            ));
        };
        if asset != self.base.asset
            || request.dry_run
            || request.expected_revision != Some(revision)
        {
            return Err(invalid("input event author source differs"));
        }
        let schema = self
            .base
            .environment
            .as_ref()
            .ok_or_else(|| invalid("standalone Blueprint action schema is absent"))?
            .operation_schema();
        cell_project::validate_domain_request(schema, request)?;
        let graph = program.main_graph;
        let definition = self.base.document.definition().id;
        let target = GraphTarget::Definition { definition, graph };
        let mut plan = Builder {
            working: self.clone(),
            original: None,
            edits: Vec::new(),
        };
        if request.operation.as_str() == "blueprint.key_event_create" {
            if request.target != graph_semantic_ref(asset.into_raw(), target)
                || self.indexes().is_function_graph(graph)
                || self
                    .interfaces
                    .iter()
                    .any(|interface| interface.graph == Some(graph))
            {
                return Err(invalid("input event requires the owning main event canvas"));
            }
            let source = behavior::required_text(request, "behavior.host_event")?;
            let binding = BlueprintInputEvent::from_host_event(source)
                .ok_or_else(|| invalid("unknown keyboard or mouse input event"))?;
            let [x, y] = ["blueprint.position_x", "blueprint.position_y"].map(|name| match request
                .arguments
                .get(name)
            {
                Some(SemanticValue::Number(value))
                    if value.is_finite() && value.abs() <= 10_000_000. =>
                {
                    Ok(*value as f32)
                }
                _ => Err(invalid("input event position is outside the canvas limit")),
            });
            let position = [x?, y?];
            let context = context
                .ok_or_else(|| invalid("input event creation requires Project confirmation"))?;
            behavior::author_identity::with_confirmed_behavior_ids(
                asset,
                revision,
                request,
                context,
                || {
                    if self.current_members.main_event_graph().is_none() {
                        plan.append(DeclKey::MainEventGraph, DeclValue::MainEventGraph(graph))?;
                    }
                    let entry = behavior::author_identity::confirmed_fresh("input-event-entry")?;
                    let event =
                        behavior::author_identity::confirmed_fresh("input-event-declaration")?;
                    let handler =
                        behavior::author_identity::confirmed_fresh("input-event-handler")?;
                    let mut node = NodeData::new(entry, NodeTemplate::BeginPlay);
                    node.title = binding.label();
                    let presentation = NodePresentation::for_node(&node, position);
                    plan.append(
                        DeclKey::Event(event),
                        DeclValue::Event(EventDeclaration {
                            id: event,
                            name: node.title.clone(),
                            parameters: Vec::new(),
                            host_event: Some(source.into()),
                            entry: Some(entry),
                        }),
                    )?;
                    plan.append(
                        DeclKey::Handler(handler),
                        DeclValue::Handler(EventHandlerDeclaration {
                            id: handler,
                            graph,
                            event,
                            entry,
                            target: None,
                            host_event: source.into(),
                        }),
                    )?;
                    plan.append(
                        DeclKey::Node(graph, entry),
                        DeclValue::Node {
                            node,
                            presentation: Some(presentation),
                        },
                    )?;
                    Ok(())
                },
            )?;
        } else {
            let ((owner_graph, entry), image) = self.image(&request.target)?;
            if owner_graph != graph || image.node.template != NodeTemplate::BeginPlay {
                return Err(invalid(
                    "input binding target is not an entry in the owning main canvas",
                ));
            }
            let mut handlers = self
                .current_members
                .handlers()
                .filter(|row| row.entry == entry && row.graph == graph);
            let handler = handlers
                .next()
                .ok_or_else(|| invalid("input handler is absent"))?;
            if handlers.next().is_some() {
                return Err(invalid("input event entry has multiple handlers"));
            }
            let event = self
                .current_members
                .event(handler.event)
                .ok_or_else(|| invalid("input event is absent"))?;
            let previous = check_event_pair(event, handler)?;
            let binding = match request.operation.as_str() {
                "blueprint.key_event_set_input" => {
                    let chosen = behavior::required_text(request, "blueprint.input_key")?;
                    let input = BlueprintInput::from_id(chosen)
                        .ok_or_else(|| invalid("unknown keyboard or mouse input"))?;
                    BlueprintInputEvent { input, ..previous }
                }
                KEY_EVENT_SET_MODIFIERS_ACTION => {
                    let [command, control, alt, shift] =
                        KEY_EVENT_MODIFIER_ARGUMENTS.map(|argument| {
                            match request.arguments.get(argument) {
                                Some(SemanticValue::Bool(value)) => Ok(*value),
                                _ => Err(invalid(format!("missing or invalid Boolean {argument}"))),
                            }
                        });
                    BlueprintInputEvent {
                        modifiers: BlueprintInputModifiers {
                            command: command?,
                            control: control?,
                            alt: alt?,
                            shift: shift?,
                        },
                        ..previous
                    }
                }
                _ => return Err(invalid("unknown input event operation")),
            };
            if previous == binding {
                let diff = SemanticDiff::default();
                return Ok(ProjectDomainDeltaResult {
                    delta: json(&Envelope {
                        definition_declarations: Payload {
                            owner: asset,
                            definition,
                            edits: Vec::new(),
                        },
                    })?,
                    diff: diff.clone(),
                    reverse_diff: diff,
                });
            }
            let (event, handler) = rebound_rows(event, handler, previous, binding);
            for (key, value) in [
                (DeclKey::Event(event.id), DeclValue::Event(event)),
                (DeclKey::Handler(handler.id), DeclValue::Handler(handler)),
            ] {
                plan.push(plan.working.replace_decl(key, Some(value))?)?;
            }
            if image.node.title == previous.label() {
                let mut node = image.node.as_ref().clone();
                node.title = binding.label();
                let value = DeclValue::Node {
                    node,
                    presentation: image.presentation,
                };
                plan.push(
                    plan.working
                        .replace_decl(DeclKey::Node(graph, entry), Some(value))?,
                )?;
            }
        }
        let payload = Payload {
            owner: asset,
            definition,
            edits: plan.edits,
        };
        payload.shape(asset)?;
        self.finish_program_declaration_batch(&plan.working, &payload, graph, false)?;
        let (diff, reverse_diff) = self.input_event_diffs(&plan.working, &payload, revision)?;
        capture_definition_candidate(candidate, plan.working);
        Ok(ProjectDomainDeltaResult {
            delta: json(&Envelope {
                definition_declarations: payload,
            })?,
            diff,
            reverse_diff,
        })
    }

    pub(in super::super) fn transition_program_declaration_batch(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        let payload = decode(self.base.asset, value)?;
        payload.validate_program_rows()?;
        let Document::Program(program) = &self.base.document else {
            return Err(invalid("declaration records require standalone Blueprint"));
        };
        if payload.definition != self.base.document.definition().id {
            return Err(invalid("declaration records belong to another Blueprint"));
        }
        let mut next = self.clone();
        for index in 0..payload.edits.len() {
            let edit = &payload.edits[if reverse {
                payload.edits.len() - 1 - index
            } else {
                index
            }];
            next.install_declaration(edit, reverse)?;
        }
        self.finish_program_declaration_batch(&next, &payload, program.main_graph, reverse)?;
        Ok(next)
    }

    fn finish_program_declaration_batch(
        &self,
        next: &Working,
        payload: &Payload,
        main: GraphId,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        let limits = DefinitionLimits::default();
        let base = self.base.document.definition();
        let count = base
            .graphs
            .iter()
            .map(|graph| graph.locals.len())
            .sum::<usize>()
            + base.types.len()
            + base.imports.len()
            + base
                .library_imports
                .iter()
                .map(|import| 1 + import.library.functions.len())
                .sum::<usize>()
            + base.bindings.len()
            + next.variables.len()
            + next.interfaces.len()
            + next.current_members.events_len()
            + next.current_members.handlers_len();
        if count > limits.declarations
            || next.indexes().live_count() > limits.nodes
            || next.indexes().live_pin_count() > limits.ports
        {
            return Err(invalid("declaration batch exceeds Blueprint author limits"));
        }
        let event_canvas = next.current_members.main_event_graph();
        if event_canvas.is_some_and(|graph| graph != main) {
            return Err(invalid(
                "declaration batch changed the owning program canvas",
            ));
        }
        let is_entry = |entry| {
            event_canvas
                .and_then(|graph| next.node_tables.get(&graph))
                .and_then(|nodes| nodes.get(&entry))
                .is_some_and(|image| image.node.template == NodeTemplate::BeginPlay)
        };
        for edit in &payload.edits {
            let row = if reverse { &edit.before } else { &edit.after };
            match row {
                Some(DeclValue::Event(event))
                    if event.entry.is_some_and(|entry| !is_entry(entry)) =>
                {
                    return Err(invalid("retained event is missing its entry"));
                }
                Some(DeclValue::Handler(handler)) => {
                    let event = next
                        .current_members
                        .event(handler.event)
                        .ok_or_else(|| invalid("handler event is missing"))?;
                    if event_canvas != Some(handler.graph)
                        || !is_entry(handler.entry)
                        || event
                            .host_event
                            .as_deref()
                            .is_some_and(|host| host != handler.host_event)
                        || event.entry.is_some_and(|entry| entry != handler.entry)
                    {
                        return Err(invalid("handler differs from the retained event"));
                    }
                    behavior::validate_handler_target(
                        event,
                        handler,
                        None,
                        &StandaloneBehaviorHost,
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn input_event_diffs(
        &self,
        next: &Working,
        payload: &Payload,
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let mut before = SemanticSnapshot::new(name("cell.blueprint"), revision);
        let next_revision = revision
            .checked_add(1)
            .ok_or_else(|| invalid("input event revision overflow"))?;
        let mut after = SemanticSnapshot::new(name("cell.blueprint"), next_revision);
        let owner = self.base.asset.into_raw();
        let snapshots = [(&mut before, self, false), (&mut after, next, true)];
        for (snapshot, state, forward) in snapshots {
            for edit in &payload.edits {
                let value = if forward { &edit.after } else { &edit.before };
                match value {
                    Some(DeclValue::Event(event)) => snapshot.nodes.push(
                        behavior::event_snapshot_node(owner, payload.definition, event)?,
                    ),
                    Some(DeclValue::Handler(handler)) => snapshot.nodes.push(
                        behavior::handler_snapshot_node(owner, payload.definition, handler)?,
                    ),
                    Some(DeclValue::Node { node, presentation }) => {
                        let DeclKey::Node(graph, _) = edit.key else {
                            unreachable!()
                        };
                        let target = GraphTarget::Definition {
                            definition: payload.definition,
                            graph,
                        };
                        let editor = state.editor(&NodeImage {
                            node: Arc::new(node.clone()),
                            presentation: presentation.clone(),
                        });
                        let family = BlueprintSemanticAdapter::new_for_graph(
                            owner,
                            target,
                            snapshot.revision,
                            &editor,
                            &state.base.registry,
                        )
                        .author_node_family_snapshot(state.schema_source(), node)
                        .ok_or_else(|| invalid("input event node projection is absent"))?;
                        let reference = node_semantic_ref(owner, target, node.id);
                        snapshot
                            .nodes
                            .extend(family.nodes.into_iter().map(|mut row| {
                                if row.reference == reference {
                                    crate::program_adapter::add_program_input_rebind_affordances(
                                        &mut row,
                                    );
                                }
                                row
                            }));
                    }
                    _ => {}
                }
            }
        }
        let mut forward =
            diff_complete_snapshots(&before, &after).map_err(|error| invalid(error.to_string()))?;
        let mut reverse =
            diff_complete_snapshots(&after, &before).map_err(|error| invalid(error.to_string()))?;
        for edit in &payload.edits {
            let (target, property, old, new) = match edit.key {
                DeclKey::Node(graph, id) if edit.before.is_none() => {
                    let target = GraphTarget::Definition {
                        definition: payload.definition,
                        graph,
                    };
                    let count = self.node_tables.get(&graph).map_or(0, |nodes| nodes.len()) as i64;
                    let DeclValue::Node { node, presentation } =
                        edit.after.as_ref().expect("new entry")
                    else {
                        unreachable!()
                    };
                    let reference = node_semantic_ref(owner, target, id);
                    for (property, value) in [
                        ("behavior.node_record", json(node)?),
                        ("behavior.node_presentation", json(presentation)?),
                        (
                            "behavior.node_order_anchor",
                            serde_json::json!({
                                "previous": edit.previous.and_then(|key| match key { DeclKey::Node(_, id) => Some(id), _ => None }),
                                "next": null,
                            }),
                        ),
                    ] {
                        push_input_diff(
                            &mut forward,
                            &mut reverse,
                            reference.clone(),
                            property,
                            None,
                            Some(SemanticValue::Text(value.to_string())),
                        );
                    }
                    (
                        graph_semantic_ref(owner, target),
                        "blueprint.node_count",
                        Some(SemanticValue::Integer(count)),
                        Some(SemanticValue::Integer(count + 1)),
                    )
                }
                DeclKey::MainEventGraph => {
                    let graph = next
                        .current_members
                        .main_event_graph()
                        .expect("new main event graph");
                    let graph = graph_semantic_ref(
                        owner,
                        GraphTarget::Definition {
                            definition: payload.definition,
                            graph,
                        },
                    );
                    (
                        behavior::definition_ref(owner, payload.definition),
                        "blueprint.main_event_graph",
                        None,
                        Some(SemanticValue::Reference(Box::new(graph))),
                    )
                }
                _ => continue,
            };
            push_input_diff(&mut forward, &mut reverse, target, property, old, new);
        }
        Ok((forward, reverse))
    }
}

fn push_input_diff(
    forward: &mut SemanticDiff,
    reverse: &mut SemanticDiff,
    target: SemanticRef,
    property: &str,
    before: Option<SemanticValue>,
    after: Option<SemanticValue>,
) {
    forward.changes.push(SemanticChange::PropertyChanged {
        target: target.clone(),
        property: name(property),
        before: before.clone(),
        after: after.clone(),
    });
    reverse.changes.push(SemanticChange::PropertyChanged {
        target,
        property: name(property),
        before: after,
        after: before,
    });
}
