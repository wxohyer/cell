//! An immutable library program is shared; actual locals, imports, initial values and endpoint belong to one slot.
use crate::{instance::BehaviorInstance, *};
use blueprint::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc};
pub(crate) fn declaration_bytes(
    signature: &blueprint_definition::PublicInterfaceSignature,
) -> usize {
    use blueprint_definition::TypeDeclarationKind;
    let ports = signature
        .inputs
        .iter()
        .chain(&signature.outputs)
        .map(|port| std::mem::size_of_val(port) + port.name.len())
        .sum::<usize>();
    let types = signature
        .required_types
        .iter()
        .chain(
            signature
                .required_import_types
                .iter()
                .flat_map(|contract| contract.types.iter()),
        )
        .map(|ty| {
            std::mem::size_of_val(ty)
                + ty.name.len()
                + match &ty.body {
                    TypeDeclarationKind::Array { .. } => 0,
                    TypeDeclarationKind::Struct { fields } => fields
                        .iter()
                        .map(|field| std::mem::size_of_val(field) + field.name.len())
                        .sum(),
                    TypeDeclarationKind::Enum { variants } => variants
                        .iter()
                        .map(|variant| std::mem::size_of_val(variant) + variant.name.len())
                        .sum(),
                }
        })
        .sum::<usize>();
    std::mem::size_of_val(signature)
        + ports
        + types
        + signature
            .required_import_types
            .iter()
            .map(std::mem::size_of_val)
            .sum::<usize>()
}
pub(crate) fn signature_bytes(signature: &CompiledPublicSignature) -> usize {
    std::mem::size_of_val(signature)
        + declaration_bytes(&signature.declaration)
        + signature
            .inputs
            .iter()
            .chain(&signature.outputs)
            .map(|port| std::mem::size_of_val(port) + port.name.len())
            .sum::<usize>()
        + signature.type_sources.len()
            * std::mem::size_of::<(blueprint_definition::ImportId, DefinitionSourceKey)>()
}
impl RunSession {
    pub fn register_binding_object(
        &mut self,
        owner: OwnerHandle,
        source: OwnerLocalSource,
    ) -> RuntimeResult<RuntimeObjectHandle> {
        self.owners.get(self.run, owner)?;
        if let Some(record) = self
            .objects
            .values()
            .find(|record| record.handle.owner == owner && record.binding_source == Some(source))
        {
            return Ok(record.handle);
        }
        let object = self.register_object(owner, source.kind)?;
        self.objects.get_mut(&object.object).unwrap().binding_source = Some(source);
        Ok(object)
    }
    pub fn register_instance_plan(
        &mut self,
        owner: OwnerHandle,
        program: Arc<CompiledProgram>,
        plan: InstanceBindingPlan,
        host: &dyn HostDispatcher,
    ) -> RuntimeResult<InstanceHandle> {
        self.ensure_open()?;
        program
            .validate()
            .map_err(|m| RuntimeError::new(RuntimeErrorKind::Protocol, m))?;
        let owner_kind = self.owners.get(self.run, owner)?.kind;
        if self.owners.get(self.run, owner)?.state != OwnerState::Preparing {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "binding plans install only during owner preparation",
            ));
        }
        self.validate_resource(plan.endpoint_source)?;
        if self
            .public_slots
            .sources
            .get(&owner)
            .is_some_and(|source| *source != plan.endpoint_source)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "behavior endpoint differs from declared public UI slot resource",
            ));
        }
        self.validate_resource(plan.definition_source.resource)?;
        if program.definition_source != Some(plan.definition_source)
            || program.owner.project != plan.definition_source.resource.project
            || program.owner.resource != plan.definition_source.resource.resource
            || program.owner.definition != plan.definition_source.definition
            || plan.binding_owner.project != plan.endpoint_source.project
            || plan.binding_owner.asset != plan.endpoint_source.resource
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "code source, endpoint source and binding site identities do not match",
            ));
        }
        let expected_kind = match plan.endpoint_source.kind {
            ResourceKind::Ui => OwnerKind::Ui,
            ResourceKind::Scene => OwnerKind::Scene,
            ResourceKind::Prefab => OwnerKind::Prefab,
            ResourceKind::Blueprint => OwnerKind::Blueprint,
            _ => {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::TypeMismatch,
                    "resource kind cannot be a behavior endpoint",
                ));
            }
        };
        if owner_kind != expected_kind
            && !(plan.endpoint_source.kind == ResourceKind::Blueprint
                && owner_kind == OwnerKind::Application)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "endpoint resource has the wrong runtime host kind",
            ));
        }
        if self.instances.values().any(|record| {
            record.handle.owner == owner
                && record
                    .binding_plan
                    .as_ref()
                    .is_some_and(|current| current.binding_owner == plan.binding_owner)
        }) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "binding slot is already instantiated in this owner",
            ));
        }
        if self.instances.len() >= self.limits.instances
            || plan.bindings.len() > self.limits.bindings_per_instance
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "binding instance capacity exceeded",
            ));
        }
        for spec in &program.required_specs {
            if host.operation_spec(spec.operation).as_ref() != Some(spec) {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Host,
                    "shared code requires an unavailable exact host contract",
                ));
            }
        }
        if plan.bindings.keys().ne(program.required_bindings.keys())
            || if program.import_templates.is_empty() {
                plan.imports.keys().ne(program.imports.keys())
            } else {
                plan.imports.keys().ne(program.import_templates.keys())
            }
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "binding/import set differs from the code's required contracts",
            ));
        }
        let mut values = BTreeMap::new();
        for (id, binding) in &plan.bindings {
            let value = match (program.required_bindings[id], binding) {
                (
                    CompiledBindingRequirement::Local { object_kind },
                    ResolvedBinding::Local(source),
                ) => {
                    if source.owner != plan.binding_owner || source.kind != object_kind {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidHandle,
                            "local binding has a foreign slot or category",
                        ));
                    }
                    let matches = self
                        .objects
                        .values()
                        .filter(|record| {
                            record.handle.owner == owner
                                && record.binding_source == Some(*source)
                                && record.handle.kind == object_kind
                        })
                        .collect::<Vec<_>>();
                    if matches.len() != 1 {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidHandle,
                            "local binding target is absent or ambiguous in the actual host",
                        ));
                    }
                    self.validate_handle(RuntimeHandle::Object(matches[0].handle))?;
                    Value::Handle(RuntimeHandle::Object(matches[0].handle))
                }
                (
                    CompiledBindingRequirement::Resource { resource_kind },
                    ResolvedBinding::Resource(resource),
                ) => {
                    if resource.kind != resource_kind {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::TypeMismatch,
                            "resource binding category differs",
                        ));
                    }
                    self.validate_resource(*resource)?;
                    Value::Resource(*resource)
                }
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch,
                        "resolved binding kind differs from requirement",
                    ));
                }
            };
            values.insert(*id, value);
        }
        for (id, resolved) in &plan.imports {
            let template = program.import_signatures.get(id).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::Protocol,
                    "shared public import lacks a resolved typed contract",
                )
            })?;
            self.validate_resource(resolved.endpoint_source)?;
            self.validate_resource(resolved.definition_source.resource)?;
            if &resolved.signature != template
                || resolved.definition_source != template.definition_source
                || resolved.qualified.project != resolved.endpoint_source.project
                || resolved.qualified.owner_asset != resolved.endpoint_source.resource
                || resolved.qualified.definition != template.declaration.qualified.definition
                || resolved.qualified.export != template.declaration.qualified.export
                || resolved.binding_owner.project != resolved.endpoint_source.project
                || resolved.binding_owner.asset != resolved.endpoint_source.resource
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "public import endpoint and code/type sources differ from the frozen contract",
                ));
            }
        }
        let handle = InstanceHandle {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        };
        let mut record = BehaviorInstance::new_with_variable_bindings(
            handle,
            program,
            plan.initial_values.clone(),
            values,
            &plan.variable_bindings,
            self.limits.variables_per_instance,
            self.limits.variable_bytes_per_instance,
        )?;
        for value in record.variables.values() {
            self.validate_value_references(value)?;
        }
        for (export, signature) in &record.program.public_signatures {
            if signature.definition_source != plan.definition_source
                || signature.declaration.qualified.project != record.program.owner.project
                || signature.declaration.qualified.owner_asset != record.program.owner.resource
                || signature.declaration.qualified.definition != record.program.owner.definition
                || signature.declaration.qualified.export != *export
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "public code declaration source differs from shared program",
                ));
            }
            let mut qualified = signature.declaration.qualified;
            qualified.project = plan.endpoint_source.project;
            qualified.owner_asset = plan.endpoint_source.resource;
            record.endpoints.insert(
                *export,
                ResolvedPublicEndpoint {
                    endpoint_source: plan.endpoint_source,
                    definition_source: plan.definition_source,
                    qualified,
                    signature: signature.clone(),
                    binding_owner: plan.binding_owner,
                },
            );
        }
        if record
            .program
            .public_interfaces
            .keys()
            .ne(record.endpoints.keys())
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "all public exports need an exact typed endpoint projection",
            ));
        }
        record.plan_bytes = std::mem::size_of::<InstanceBindingPlan>()
            + plan.bindings.len()
                * std::mem::size_of::<(blueprint_definition::BindingId, ResolvedBinding)>()
            + plan.variable_bindings.len()
                * std::mem::size_of::<(
                    blueprint_definition::VariableId,
                    blueprint_definition::BindingId,
                )>()
            + plan
                .initial_values
                .values()
                .map(|value| crate::events::value_bytes(value).unwrap_or(usize::MAX))
                .fold(0usize, usize::saturating_add)
            + plan
                .imports
                .values()
                .map(|import| std::mem::size_of_val(import) + signature_bytes(&import.signature))
                .fold(0usize, usize::saturating_add)
            + record
                .endpoints
                .values()
                .map(|endpoint| {
                    std::mem::size_of_val(endpoint) + signature_bytes(&endpoint.signature)
                })
                .fold(0usize, usize::saturating_add);
        record.source_resource = Some(plan.endpoint_source);
        record.binding_plan = Some(plan);
        self.preflight_inherited_debug_policy(&record.program)?;
        if self
            .live_bytes()
            .saturating_add(record.variable_bytes)
            .saturating_add(record.plan_bytes)
            > self.limits.live_bytes
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "instance variable state exceeds session capacity",
            ));
        }
        self.instances.insert(handle.instance, record);
        Ok(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn resource(project: cell_id::CellId, kind: ResourceKind) -> FrozenResourceRef {
        FrozenResourceRef {
            project,
            resource: SystemIdGenerator.generate::<OwnerId>().into_raw(),
            kind,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator.generate::<OwnerId>().into_raw(),
            },
        }
    }
    #[test]
    fn exact_shared_program_arc_has_two_independent_sites_and_local_values() {
        let project = SystemIdGenerator.generate::<OwnerId>().into_raw();
        let code = resource(project, ResourceKind::BlueprintLibrary);
        let a_source = resource(project, ResourceKind::Ui);
        let b_source = resource(project, ResourceKind::Ui);
        let source = DefinitionSourceKey {
            resource: code,
            definition: SystemIdGenerator.generate(),
        };
        let local = SystemIdGenerator.generate();
        let counter = SystemIdGenerator.generate();
        let bound_default = SystemIdGenerator.generate();
        let mut program = CompiledProgram::new(SourceOwner {
            project,
            resource: code.resource,
            definition: source.definition,
        });
        program.definition_source = Some(source);
        program.required_bindings.insert(
            local,
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        );
        program
            .variables
            .insert(counter, (ValueType::Int, Value::Int(0)));
        program
            .variables
            .insert(bound_default, (ValueType::Handle, Value::None));
        program.variable_bindings.insert(bound_default, local);
        let export = SystemIdGenerator.generate();
        let port = SystemIdGenerator.generate();
        let signature = blueprint_definition::PublicInterfaceSignature {
            qualified: blueprint_definition::QualifiedInterface {
                project,
                owner_asset: code.resource,
                definition: source.definition,
                export,
            },
            declaration_source: Some(blueprint_definition::DeclarationSource {
                project,
                asset: code.resource,
                definition: source.definition,
                pinned_revision: match code.version {
                    ResourceVersion::Published { revision } => Some(revision),
                    _ => None,
                },
            }),
            kind: blueprint_definition::InterfaceKind::Property,
            required_types: vec![],
            required_import_types: vec![],
            inputs: vec![],
            outputs: vec![blueprint_definition::PortDeclaration {
                id: port,
                name: "counter".into(),
                data_type: blueprint_definition::PinType::Integer,
            }],
        };
        program.public_interfaces.insert(
            export,
            CompiledPublicInterface {
                signature: signature.clone(),
                implementation: CompiledPublicImplementation::Property { variable: counter },
            },
        );
        program.public_signatures.insert(
            export,
            CompiledPublicSignature {
                declaration: signature,
                definition_source: source,
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: port,
                    name: "counter".into(),
                    ty: ValueType::Int,
                }],
                type_sources: Default::default(),
            },
        );
        let graph_id = SystemIdGenerator.generate();
        let handler_id = SystemIdGenerator.generate();
        let event = SystemIdGenerator.generate();
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        program.graphs.insert(graph_id, Arc::new(graph));
        program.entries.insert(
            EntryKey::Handler(handler_id),
            CompiledEntry {
                graph: graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.event_schemas.insert(event, vec![]);
        program.handlers.push(CompiledHandler {
            event,
            entry: EntryKey::Handler(handler_id),
            order: 0,
            host_event: "ui.activate".into(),
            target: Some(local),
        });
        let program = Arc::new(program);
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session
            .freeze_resources(vec![code, a_source, b_source])
            .unwrap();
        let mut host = NullHost;
        let a = session.create_owner(OwnerKind::Ui, None).unwrap();
        let b = session.create_owner(OwnerKind::Ui, None).unwrap();
        let a_site = BindingOwner {
            project,
            asset: a_source.resource,
            slot: SystemIdGenerator.generate(),
        };
        let b_site = BindingOwner {
            project,
            asset: b_source.resource,
            slot: SystemIdGenerator.generate(),
        };
        let a_local = OwnerLocalSource {
            owner: a_site,
            kind: ObjectKind::UiWidget,
            object: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        };
        let b_local = OwnerLocalSource {
            owner: b_site,
            kind: ObjectKind::UiWidget,
            object: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        };
        let a_object = session.register_binding_object(a, a_local).unwrap();
        let b_object = session.register_binding_object(b, b_local).unwrap();
        assert!(
            session
                .register_instance_plan(
                    a,
                    program.clone(),
                    InstanceBindingPlan {
                        binding_owner: a_site,
                        endpoint_source: a_source,
                        definition_source: source,
                        bindings: [(local, ResolvedBinding::Local(b_local))].into(),
                        initial_values: Default::default(),
                        variable_bindings: Default::default(),
                        imports: Default::default()
                    },
                    &host
                )
                .is_err()
        );
        assert!(session.instances.is_empty());
        let a_instance = session
            .register_instance_plan(
                a,
                program.clone(),
                InstanceBindingPlan {
                    binding_owner: a_site,
                    endpoint_source: a_source,
                    definition_source: source,
                    bindings: [(local, ResolvedBinding::Local(a_local))].into(),
                    initial_values: Default::default(),
                    variable_bindings: [(bound_default, local)].into(),
                    imports: Default::default(),
                },
                &host,
            )
            .unwrap();
        let b_instance = session
            .register_instance_plan(
                b,
                program.clone(),
                InstanceBindingPlan {
                    binding_owner: b_site,
                    endpoint_source: b_source,
                    definition_source: source,
                    bindings: [(local, ResolvedBinding::Local(b_local))].into(),
                    initial_values: Default::default(),
                    variable_bindings: Default::default(),
                    imports: Default::default(),
                },
                &host,
            )
            .unwrap();
        assert!(Arc::ptr_eq(
            &session.instance(a_instance).unwrap().program,
            &session.instance(b_instance).unwrap().program
        ));
        assert_ne!(a_object, b_object);
        assert_eq!(
            session.variable(a_instance, bound_default).unwrap(),
            Value::Handle(RuntimeHandle::Object(a_object))
        );
        assert_eq!(
            session.variable(b_instance, bound_default).unwrap(),
            Value::None
        );
        assert_eq!(program.variable_bindings[&bound_default], local);
        assert_eq!(
            session.instance(a_instance).unwrap().bindings[&local],
            Value::Handle(RuntimeHandle::Object(a_object))
        );
        assert_eq!(
            session.instance(b_instance).unwrap().bindings[&local],
            Value::Handle(RuntimeHandle::Object(b_object))
        );
        session.mount_owner(a, &mut host).unwrap();
        session.mount_owner(b, &mut host).unwrap();
        let a_target = LocalSource {
            owner: SourceOwner {
                project,
                resource: a_source.resource,
                definition: source.definition,
            },
            kind: ObjectKind::UiWidget,
            object: a_local.object,
        };
        let b_target = LocalSource {
            owner: SourceOwner {
                project,
                resource: b_source.resource,
                definition: source.definition,
            },
            kind: ObjectKind::UiWidget,
            object: b_local.object,
        };
        assert_eq!(
            session
                .host_event_routes(a_instance, "ui.activate", Some(a_target))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            session
                .host_event_routes(b_instance, "ui.activate", Some(b_target))
                .unwrap()
                .len(),
            1
        );
        assert!(
            session
                .host_event_routes(a_instance, "ui.activate", Some(b_target))
                .is_err()
        );
        assert!(
            session
                .host_event_routes(
                    a_instance,
                    "ui.activate",
                    Some(LocalSource {
                        object: b_local.object,
                        ..a_target
                    })
                )
                .unwrap()
                .is_empty()
        );
        let a_public = session.observe_public_interfaces(a_instance).unwrap();
        let b_public = session.observe_public_interfaces(b_instance).unwrap();
        assert_eq!(a_public[0].definition_source, Some(source));
        assert_eq!(a_public[0].endpoint_source, Some(a_source));
        assert_eq!(a_public[0].binding_owner, Some(a_site));
        assert_eq!(
            a_public[0].signature.qualified.owner_asset,
            a_source.resource
        );
        assert_eq!(
            b_public[0].signature.qualified.owner_asset,
            b_source.resource
        );
        assert_eq!(
            a_public[0]
                .signature
                .declaration_source
                .as_ref()
                .unwrap()
                .asset,
            code.resource
        );
        session
            .set_variable(a_instance, counter, Value::Int(3))
            .unwrap();
        assert_eq!(
            session.variable(b_instance, counter).unwrap(),
            Value::Int(0)
        );
        // The static import refers to Library code; its plan selects one exact host endpoint.
        let caller_source = DefinitionSourceKey {
            definition: SystemIdGenerator.generate(),
            ..source
        };
        let mut caller_program = CompiledProgram::new(SourceOwner {
            definition: caller_source.definition,
            ..program.owner
        });
        caller_program.definition_source = Some(caller_source);
        let import = SystemIdGenerator.generate();
        let resource_binding = SystemIdGenerator.generate();
        let contract = program.public_signatures[&export].clone();
        caller_program.required_bindings.insert(
            resource_binding,
            CompiledBindingRequirement::Resource {
                resource_kind: ResourceKind::Ui,
            },
        );
        caller_program
            .import_signatures
            .insert(import, contract.clone());
        caller_program.import_templates.insert(
            import,
            CompiledInterfaceImportTemplate {
                binding: resource_binding,
                signature: contract.declaration.clone(),
            },
        );
        let caller_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let caller_plan = InstanceBindingPlan {
            binding_owner: BindingOwner {
                slot: SystemIdGenerator.generate(),
                ..b_site
            },
            endpoint_source: b_source,
            definition_source: caller_source,
            bindings: [(resource_binding, ResolvedBinding::Resource(a_source))].into(),
            initial_values: Default::default(),
            variable_bindings: Default::default(),
            imports: [(
                import,
                ResolvedPublicImport {
                    endpoint_source: a_source,
                    definition_source: source,
                    qualified: blueprint_definition::QualifiedInterface {
                        owner_asset: a_source.resource,
                        ..contract.declaration.qualified
                    },
                    signature: contract,
                    binding_owner: a_site,
                },
            )]
            .into(),
        };
        let mut wrong = caller_plan.clone();
        wrong
            .imports
            .get_mut(&import)
            .unwrap()
            .definition_source
            .definition = SystemIdGenerator.generate();
        let caller_program = Arc::new(caller_program);
        assert!(
            session
                .register_instance_plan(caller_owner, caller_program.clone(), wrong, &host)
                .is_err()
        );
        assert_eq!(session.instances.len(), 2);
        let caller = session
            .register_instance_plan(caller_owner, caller_program, caller_plan, &host)
            .unwrap();
        session.mount_owner(caller_owner, &mut host).unwrap();
        let lease = session
            .resolve_public_endpoint(caller, import, RuntimeHandle::Instance(a_instance))
            .unwrap();
        assert_eq!(session.get_public_property(&lease).unwrap(), Value::Int(3));
        assert!(
            session
                .resolve_public_endpoint(caller, import, RuntimeHandle::Instance(b_instance))
                .is_err()
        );
        session.close_owner(a, &mut host).unwrap();
        assert!(session.variable(a_instance, counter).is_err());
        assert_eq!(
            session.variable(b_instance, counter).unwrap(),
            Value::Int(0)
        );
        assert!(
            session
                .validate_handle(RuntimeHandle::Object(a_object))
                .is_err()
        );
        assert!(
            session
                .validate_handle(RuntimeHandle::Object(b_object))
                .is_ok()
        );
    }
}
