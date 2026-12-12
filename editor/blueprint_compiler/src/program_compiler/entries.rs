//! Register handlers, callable entries and public interfaces against the lowered graphs.
use super::*;

struct HostEventParameterRule {
    name: &'static str,
    data_type: PinType,
}
struct HostEventRule {
    host_event: &'static str,
    requires_scene_or_prefab: bool,
    required_target_kind: Option<blueprint::ObjectKind>,
    parameters: &'static [HostEventParameterRule],
}
const HOST_EVENT_RULES: &[HostEventRule] = &[HostEventRule {
    host_event: "audio.ended",
    requires_scene_or_prefab: true,
    required_target_kind: Some(blueprint::ObjectKind::AudioSource),
    parameters: &[
        HostEventParameterRule {
            name: "serial",
            data_type: PinType::Integer,
        },
        HostEventParameterRule {
            name: "reason",
            data_type: PinType::Text,
        },
    ],
}];

fn validate_host_event_rule(
    module: CompileModuleKind,
    handler: &EventHandlerDeclaration,
    event: &EventDeclaration,
    required_bindings: &BTreeMap<BindingId, blueprint::CompiledBindingRequirement>,
) -> Result<(), ProgramCompileError> {
    if handler
        .host_event
        .starts_with(blueprint_definition::BlueprintInputEvent::HOST_PREFIX)
    {
        if !matches!(module, CompileModuleKind::Blueprint { .. })
            || blueprint_definition::BlueprintInputEvent::from_host_event(&handler.host_event)
                .is_none()
            || handler.target.is_some()
            || !event.parameters.is_empty()
        {
            return Err(error("invalid standalone Blueprint input event contract"));
        }
        return Ok(());
    }
    let Some(rule) = HOST_EVENT_RULES
        .iter()
        .find(|rule| rule.host_event == handler.host_event)
    else {
        return Ok(());
    };
    if rule.requires_scene_or_prefab
        && !matches!(module, CompileModuleKind::Scene | CompileModuleKind::Prefab)
    {
        return Err(error(format!(
            "{} requires a Scene or Prefab host",
            rule.host_event
        )));
    }
    if let Some(expected_kind) = rule.required_target_kind {
        let target = handler.target.ok_or_else(|| {
            error(format!(
                "{} requires a {:?} target",
                rule.host_event, expected_kind
            ))
        })?;
        let actual_kind = match required_bindings.get(&target) {
            Some(blueprint::CompiledBindingRequirement::Local { object_kind }) => {
                Some(*object_kind)
            }
            _ => None,
        };
        if actual_kind != Some(expected_kind) {
            return Err(error(format!(
                "{} requires a {:?} target",
                rule.host_event, expected_kind
            )));
        }
    }
    if event.parameters.len() != rule.parameters.len()
        || event
            .parameters
            .iter()
            .zip(rule.parameters)
            .any(|(actual, expected)| {
                actual.name != expected.name || actual.data_type != expected.data_type
            })
    {
        return Err(error(format!(
            "{} has mismatched host event parameter signature",
            rule.host_event
        )));
    }
    Ok(())
}

pub(super) fn register(
    input: &CompileDefinitionInput<'_>,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
    program: &mut CompiledProgram,
) -> Result<(), ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        module,
        ..
    } = *input;
    let resolver = |ty: PinType| -> Result<ValueType, ProgramCompileError> {
        crate::typed_compiler::resolve_author_type_with_context(context, ty)
    };
    for (order, handler) in definition.handlers.iter().enumerate() {
        if let Some(id) = handler.target {
            let Some(blueprint::CompiledBindingRequirement::Local { object_kind }) =
                program.required_bindings.get(&id)
            else {
                return Err(error("handler target binding is unresolved"));
            };
            if matches!(module, CompileModuleKind::Ui)
                && *object_kind != blueprint::ObjectKind::UiWidget
            {
                return Err(error("handler target binding category mismatch"));
            }
        }
        let graph = definition
            .graph(handler.graph)
            .ok_or_else(|| error("handler references a missing graph"))?;
        let node = graph
            .nodes
            .iter()
            .find(|n| n.id == handler.entry)
            .ok_or_else(|| error("event entry is missing"))?;
        let event = definition
            .events
            .iter()
            .find(|e| e.id == handler.event)
            .ok_or_else(|| error("handler references an undeclared event"))?;
        validate_host_event_rule(module, handler, event, &program.required_bindings)?;
        let input_binding = BlueprintInputEvent::from_host_event(&handler.host_event);
        if !node.enabled {
            if input_binding.is_some() {
                continue;
            }
            return Err(error("event entry is disabled"));
        }
        let node_id = if node.template == NodeTemplate::InputEvent {
            let binding = input_binding.ok_or_else(|| error("invalid Input Event binding"))?;
            input_event_entry_id(node.id, binding.phase)
        } else {
            runtime_id(node.id)
        };
        let key = EntryKey::Handler(handler.id);
        program.entries.insert(
            key,
            CompiledEntry {
                graph: handler.graph,
                node: node_id,
                inputs: entry_ports(&event.parameters, &resolver)?,
                outputs: Vec::new(),
            },
        );
        program.handlers.push(CompiledHandler {
            event: handler.event,
            entry: key,
            order: order as u32,
            host_event: handler.host_event.clone(),
            target: handler.target,
        });
        let startup = match module {
            CompileModuleKind::Blueprint { .. } => "blueprint.ready",
            CompileModuleKind::Ui => "ui.mount",
            CompileModuleKind::Scene => "scene.ready",
            CompileModuleKind::Prefab => "prefab.ready",
            CompileModuleKind::Effect => "effect.ready",
            CompileModuleKind::Utility => "",
        };
        if handler.host_event == startup && handler.target.is_none() {
            program.startup.push(key);
        }
    }
    for export in &definition.interfaces {
        if matches!(
            export.kind,
            InterfaceKind::Function | InterfaceKind::Command | InterfaceKind::Task
        ) {
            let gid = export
                .graph
                .ok_or_else(|| error("interface graph is unselected"))?;
            let graph = definition
                .graph(gid)
                .ok_or_else(|| error("interface references a missing graph"))?;
            let mut entries = graph.nodes.iter().filter(|n| {
                n.enabled
                    && n.template
                        == (if export.kind == InterfaceKind::Function {
                            NodeTemplate::FunctionEntry
                        } else {
                            NodeTemplate::BeginPlay
                        })
            });
            let (Some(entry), None) = (entries.next(), entries.next()) else {
                return Err(ProgramCompileError {
                    graph: Some(gid),
                    node: None,
                    message: "函数子图必须包含唯一的函数入口；旧事件入口不受支持，请重新创建函数"
                        .into(),
                });
            };
            let key = if export.kind == InterfaceKind::Task {
                EntryKey::Task(export.id)
            } else {
                EntryKey::Function(export.id)
            };
            if matches!(key, EntryKey::Function(_)) {
                program.function_purities.insert(export.id, export.purity);
            }
            program.entries.insert(
                key,
                CompiledEntry {
                    graph: gid,
                    node: runtime_id(entry.id),
                    inputs: entry_ports(&export.inputs, &resolver)?,
                    outputs: entry_ports(&export.outputs, &resolver)?,
                },
            );
        }
    }
    for export in &definition.interfaces {
        if export.visibility != InterfaceVisibility::Public {
            continue;
        }
        let qualified = QualifiedInterface {
            project: owner.project,
            owner_asset: owner.resource,
            definition: definition.id,
            export: export.id,
        };
        // Incomplete or non-public callables stay local. Every exposed interface carries
        // its resolved type signature and exact definition source.
        let declaration_source = DeclarationSource {
            project: owner.project,
            asset: owner.resource,
            definition: definition.id,
            pinned_revision: match input.source.resource.version {
                blueprint::ResourceVersion::Published { revision } => Some(revision),
                _ => None,
            },
        };
        if let Ok(mut signature) =
            public_interface_signature_with_source(definition, qualified, declaration_source)
        {
            signature.declaration_source = Some(declaration_source);
            program.public_signatures.insert(
                export.id,
                blueprint::CompiledPublicSignature {
                    declaration: signature.clone(),
                    definition_source: input.source,
                    inputs: entry_ports(&signature.inputs, &resolver)?,
                    outputs: entry_ports(&signature.outputs, &resolver)?,
                    type_sources: compiled_import_sources(input.imports)?,
                    library_type_sources: compiled_library_sources(
                        context.library_imports,
                        input.imports,
                    )?,
                },
            );
            let implementation = match export.kind {
                InterfaceKind::Property => CompiledPublicImplementation::Property {
                    variable: export
                        .variable
                        .ok_or_else(|| error("public property variable is unselected"))?,
                },
                InterfaceKind::Command | InterfaceKind::Function => {
                    CompiledPublicImplementation::Entry {
                        entry: EntryKey::Function(export.id),
                    }
                }
                InterfaceKind::Event => {
                    let event = definition
                        .events
                        .iter()
                        .find(|e| Some(e.id) == export.event)
                        .ok_or_else(|| error("public event references a missing event"))?;
                    CompiledPublicImplementation::Event {
                        event: event.id,
                        port_map: signature
                            .inputs
                            .iter()
                            .zip(&event.parameters)
                            .map(|(a, b)| (a.id, b.id))
                            .collect(),
                    }
                }
                InterfaceKind::Task => CompiledPublicImplementation::Entry {
                    entry: EntryKey::Task(export.id),
                },
            };
            program.public_interfaces.insert(
                export.id,
                CompiledPublicInterface {
                    signature,
                    implementation,
                },
            );
        }
    }
    Ok(())
}
