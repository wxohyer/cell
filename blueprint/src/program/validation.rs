//! CompiledProgram 类型解析、签名一致性与静态校验实现。

use super::*;

impl CompiledProgram {
    pub fn function_purity(&self, id: ExportId) -> blueprint_definition::FunctionPurity {
        self.function_purities.get(&id).copied().unwrap_or_default()
    }

    fn validate_function_purities(&self) -> Result<(), String> {
        use blueprint_definition::FunctionPurity;
        for (id, purity) in &self.function_purities {
            let entry = self
                .entries
                .get(&EntryKey::Function(*id))
                .ok_or("function purity references an undeclared function")?;
            let graph = self
                .graphs
                .get(&entry.graph)
                .ok_or("function graph missing")?;
            if *purity == FunctionPurity::Pure {
                for node in graph.nodes.values() {
                    if node.kind.has_external_effect()
                        || node.kind.can_suspend()
                        || matches!(&node.kind, crate::NodeKind::LibraryFunction { call }
                            if call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
                    {
                        return Err(format!(
                            "pure function contains an external effect or suspension: {}",
                            node.id
                        ));
                    }
                    let callee = match node.kind {
                        crate::NodeKind::CallFunction { export, .. } => Some(export),
                        crate::NodeKind::ForEach {
                            body: EntryKey::Function(export),
                            ..
                        } => Some(export),
                        crate::NodeKind::ForEach {
                            body: EntryKey::Task(_),
                            ..
                        } => return Err("pure function cannot iterate a task".into()),
                        _ => None,
                    };
                    if callee.is_some_and(|id| self.function_purity(id) != FunctionPurity::Pure) {
                        return Err("pure function cannot call an impure function".into());
                    }
                }
            }
        }
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                let (key, declared) = match &node.kind {
                    crate::NodeKind::CallFunction { export, purity, .. } => {
                        (EntryKey::Function(*export), Some(*purity))
                    }
                    _ => continue,
                };
                let entry = self.entries.get(&key).ok_or("called entry is undeclared")?;
                if let (EntryKey::Function(id), Some(purity)) = (key, declared)
                    && purity != self.function_purity(id)
                {
                    return Err("call purity differs from the declared function".into());
                }
                for (actual, ports) in [
                    (&node.input_types, &entry.inputs),
                    (&node.output_types, &entry.outputs),
                ] {
                    if actual.len() != ports.len()
                        || ports.iter().any(|port| {
                            actual
                                .get(&port.id.to_string())
                                .or_else(|| actual.get(&port.name))
                                != Some(&port.ty)
                        })
                    {
                        return Err("function call signature differs from its entry".into());
                    }
                }
            }
        }
        Ok(())
    }
    pub fn import_signature(
        &self,
        import: &blueprint_definition::ImportId,
    ) -> Option<&blueprint_definition::PublicInterfaceSignature> {
        self.import_templates
            .get(import)
            .map(|value| &value.signature)
            .or_else(|| self.imports.get(import).map(|value| &value.signature))
    }
    pub fn resolve_pin_type(&self, ty: blueprint_definition::PinType) -> Result<ValueType, String> {
        use blueprint_definition::PinType as P;
        match ty {
            P::NamedType(id) => {
                let source = self
                    .definition_source
                    .ok_or("named type lacks code source")?;
                let key = crate::TypeKey {
                    source: source.into(),
                    id,
                };
                if !self.types.contains_key(&key) {
                    return Err("named type is undeclared".into());
                }
                Ok(ValueType::Typed(key))
            }
            P::ImportedType { import, type_id } => {
                let signature = self
                    .import_signatures
                    .get(&import)
                    .ok_or("imported type lacks resolved import signature")?;
                let source = Self::contract_source(signature, type_id)?;
                let key = crate::TypeKey {
                    source: source.into(),
                    id: type_id,
                };
                if !self.types.contains_key(&key) {
                    return Err("imported type is undeclared".into());
                }
                Ok(ValueType::Typed(key))
            }
            P::LibraryType { import, type_id } => self.library_type(import, type_id),
            P::ImportedLibraryType {
                import,
                library,
                type_id,
            } => {
                let signature = self
                    .import_signatures
                    .get(&import)
                    .ok_or("library type lacks resolved public import")?;
                let source = signature
                    .library_type_sources
                    .get(&library)
                    .ok_or("public library source is missing")?;
                self.checked_library_type(source, type_id)
            }
            _ => builtin_value_type(ty),
        }
    }
    pub fn library_type(
        &self,
        import: blueprint_definition::LibraryImportId,
        type_id: blueprint_definition::TypeId,
    ) -> Result<ValueType, String> {
        let source = self
            .library_type_sources
            .get(&import)
            .ok_or("library type lacks actual import source")?;
        self.checked_library_type(source, type_id)
    }
    fn checked_library_type(
        &self,
        source: &Arc<crate::LibraryTypeSource>,
        id: blueprint_definition::TypeId,
    ) -> Result<ValueType, String> {
        let key = crate::TypeKey {
            source: crate::TypeSource::Library(source.clone()),
            id,
        };
        let canonical = self
            .types
            .get_key_value(&key)
            .ok_or("library type is undeclared in receiver table")?
            .0;
        Ok(ValueType::Typed(canonical.clone()))
    }
    fn contract_source(
        signature: &crate::CompiledPublicSignature,
        id: blueprint_definition::TypeId,
    ) -> Result<crate::DefinitionSourceKey, String> {
        let address = signature
            .declaration
            .unique_definition_type_address(id)
            .map_err(|error| error.to_string())?;
        let blueprint_definition::PublicTypeContract::Definition {
            source: declaration,
            ..
        } = signature
            .declaration
            .type_contract(address)
            .map_err(|error| error.to_string())?
        else {
            return Err("definition contract requires actual definition source".into());
        };
        let local = signature
            .declaration
            .required_types
            .iter()
            .any(|ty| ty.id == id);
        let sources = std::iter::once(signature.definition_source)
            .chain(signature.type_sources.values().copied().filter(|_| !local))
            .filter(|source| {
                source.resource.project == declaration.project
                    && source.resource.resource == declaration.asset
                    && source.definition == declaration.definition
                    && declaration.pinned_revision.is_none_or(|revision| {
                        source.resource.version == ResourceVersion::Published { revision }
                    })
            })
            .collect::<std::collections::BTreeSet<_>>();
        if sources.len() != 1 {
            return Err("ambiguous or missing frozen public type source".into());
        }
        Ok(*sources.first().unwrap())
    }
    fn signature_type(
        &self,
        signature: &blueprint_definition::PublicInterfaceSignature,
        port: &blueprint_definition::PortDeclaration,
    ) -> Result<ValueType, String> {
        use blueprint_definition::PinType as P;
        let resolved = self
            .public_signatures
            .values()
            .chain(self.import_signatures.values())
            .find(|resolved| &resolved.declaration == signature);
        if let Some(resolved) = resolved {
            let compiled = resolved
                .inputs
                .iter()
                .chain(&resolved.outputs)
                .find(|candidate| candidate.id == port.id && candidate.name == port.name)
                .ok_or("resolved public port identity missing")?;
            let expected = match port.data_type {
                P::NamedType(id) => ValueType::Typed(crate::TypeKey {
                    source: Self::contract_source(resolved, id)?.into(),
                    id,
                }),
                P::ImportedType { type_id, .. } => ValueType::Typed(crate::TypeKey {
                    source: Self::contract_source(resolved, type_id)?.into(),
                    id: type_id,
                }),
                P::LibraryType { import, type_id }
                | P::ImportedLibraryType {
                    library: import,
                    type_id,
                    ..
                } => {
                    let source = resolved
                        .library_type_sources
                        .get(&import)
                        .ok_or("public library type has no frozen source")?;
                    self.checked_library_type(source, type_id)?
                }
                ty => builtin_value_type(ty)?,
            };
            if compiled.ty != expected {
                return Err("resolved public port type differs from declaration".into());
            }
            if let ValueType::Typed(ref key) = expected
                && !self.types.contains_key(&key)
            {
                return Err("public type table closure missing".into());
            }
            Ok(expected)
        } else {
            public_value_type(port.data_type)
        }
    }
    fn public_ports_match(
        &self,
        signature: &blueprint_definition::PublicInterfaceSignature,
        ports: &[blueprint_definition::PortDeclaration],
        entry: &[EntryPort],
    ) -> Result<bool, String> {
        if ports.len() != entry.len() {
            return Ok(false);
        }
        for (decl, compiled) in ports.iter().zip(entry) {
            if decl.id != compiled.id
                || decl.name != compiled.name
                || self.signature_type(signature, decl)? != compiled.ty
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn validate_resolved_signature(
        &self,
        raw: &blueprint_definition::PublicInterfaceSignature,
        resolved: &crate::CompiledPublicSignature,
    ) -> Result<(), String> {
        if let Some(source) = &raw.declaration_source {
            if source.project != resolved.definition_source.resource.project
                || source.asset != resolved.definition_source.resource.resource
                || source.definition != resolved.definition_source.definition
            {
                return Err("declared public code source differs from resolved code".into());
            }
            if let Some(pin) = source.pinned_revision
                && !matches!(resolved.definition_source.resource.version,ResourceVersion::Published {revision} if revision==pin)
            {
                return Err("public source pin differs from frozen code".into());
            }
        }
        if raw != &resolved.declaration
            || raw.qualified.project != resolved.definition_source.resource.project
            || raw.qualified.definition != resolved.definition_source.definition
            || raw.inputs.len() != resolved.inputs.len()
            || raw.outputs.len() != resolved.outputs.len()
        {
            return Err("resolved signature declaration/source/arity mismatch".into());
        }
        if resolved.library_type_sources.len() != raw.required_library_types.len() {
            return Err("public library source set differs from retained contract".into());
        }
        for import in &raw.required_library_types {
            let source = resolved
                .library_type_sources
                .get(&import.id)
                .ok_or("public library source missing actual import")?;
            if source.identity() != &import.library.identity()
                || source.package_source() != import.package_source
            {
                return Err("public library identity/provenance differs".into());
            }
            let first = import
                .callables
                .first()
                .ok_or("public library lacks exact publication")?;
            let publication = match (&source.publication(), &first.implementation) {
                (
                    crate::LibraryTypePublication::Builtin { release, targets },
                    blueprint_definition::function_library::ImplementationRef::Builtin {
                        implementation_release,
                        targets: actual,
                    },
                ) => {
                    release == implementation_release
                        && targets.len() == actual.len()
                        && targets.iter().all(|target| actual.contains(target))
                }
                (
                    crate::LibraryTypePublication::Wasm { package_digest },
                    blueprint_definition::function_library::ImplementationRef::Wasm {
                        package_digest: actual,
                        ..
                    },
                ) => package_digest == actual,
                _ => false,
            };
            if !publication {
                return Err("public library publication differs".into());
            }
            let table = crate::compile_library_type_table(source, &import.library.types)?;
            for (key, body) in table {
                if self.types.get(&key) != Some(&body) {
                    return Err(
                        "public library declaration closure differs from actual receiver table"
                            .into(),
                    );
                }
            }
        }
        for (raw, compiled) in raw
            .inputs
            .iter()
            .chain(&raw.outputs)
            .zip(resolved.inputs.iter().chain(&resolved.outputs))
        {
            if raw.id != compiled.id
                || raw.name != compiled.name
                || self.signature_type(&resolved.declaration, raw)? != compiled.ty
            {
                return Err("resolved signature port mismatch".into());
            }
        }
        Ok(())
    }
    pub fn new_with_source(
        owner: SourceOwner,
        source: crate::DefinitionSourceKey,
    ) -> Result<Self, String> {
        if owner.project != source.resource.project
            || owner.resource != source.resource.resource
            || owner.definition != source.definition
        {
            return Err("definition source differs from code owner".into());
        }
        let mut program = Self::new(owner);
        program.definition_source = Some(source);
        Ok(program)
    }
    pub fn validate(&self) -> Result<(), String> {
        crate::validate_type_table(&self.types)?;
        self.validate_function_purities()?;
        if self.required_library_calls.len() > 256
            || self
                .required_library_calls
                .iter()
                .map(|c| c.retained_bytes())
                .fold(0usize, usize::saturating_add)
                > 4 * 1024 * 1024
        {
            return Err("compiled library bindings exceed budget".into());
        }
        for call in &self.required_library_calls {
            if let Some(target) = call.context_target() {
                if self.required_bindings.get(&target)
                    != Some(&crate::CompiledBindingRequirement::Local {
                        object_kind: call
                            .spec()
                            .host_context
                            .ok_or("bound library context metadata is missing")?
                            .bound_object_kind()
                            .ok_or("expected bound object context")?,
                    })
                {
                    return Err(
                        "bound library context differs from required local object kind".into(),
                    );
                }
            }
            if let Some(import) = call.public_context_import() {
                call.validate_public_signature(
                    self.import_signatures
                        .get(&import)
                        .ok_or("public library import is missing")?,
                )?;
            }
            call.preflight_parameter_projection(&self.types, Default::default())
                .map_err(|e| e.to_string())?;
        }
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                if let crate::NodeKind::LibraryFunction { call }
                | crate::NodeKind::LibraryTask { call } = &node.kind
                {
                    let mut expected_outputs = call.output_types();
                    expected_outputs.extend(call.error_output_types());
                    if !self
                        .required_library_calls
                        .iter()
                        .any(|registered| Arc::ptr_eq(registered, call))
                        || call.is_task()
                            != matches!(node.kind, crate::NodeKind::LibraryTask { .. })
                        || node.input_types.iter().collect::<BTreeMap<_, _>>()
                            != call.input_types().iter().collect::<BTreeMap<_, _>>()
                        || node.output_types.iter().collect::<BTreeMap<_, _>>()
                            != expected_outputs.iter().collect::<BTreeMap<_, _>>()
                        || node.outputs.len() != expected_outputs.len()
                        || node
                            .outputs
                            .iter()
                            .any(|pin| !expected_outputs.contains_key(pin))
                        || node
                            .outputs
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            != node.outputs.len()
                    {
                        return Err("library node differs from frozen binding".into());
                    }
                    for (pin, (source, output)) in &node.inputs {
                        if graph
                            .nodes
                            .get(source)
                            .is_none_or(|n| n.output_type(output) != node.input_type(pin))
                        {
                            return Err("library input requires exact type; use an explicit conversion node".into());
                        }
                    }
                }
            }
        }
        if !self.required_bindings.is_empty() && self.definition_source.is_none() {
            return Err("static binding code requires exact definition source".into());
        }
        for (graph, node) in self.sources.debug_sources.keys() {
            if !self
                .graphs
                .get(graph)
                .is_some_and(|graph| graph.nodes.contains_key(node))
            {
                return Err("debug boundary has foreign graph/node identity".into());
            }
        }
        if let Some(source) = self.definition_source
            && (source.resource.project != self.owner.project
                || source.resource.resource != self.owner.resource
                || source.definition != self.owner.definition)
        {
            return Err("definition source differs from code owner".into());
        }
        if !self.types.is_empty() && self.definition_source.is_none() {
            return Err("typed program requires exact definition source".into());
        }

        let limits = blueprint_definition::DefinitionLimits::default();
        if self.graphs.len() > limits.graphs
            || self
                .graphs
                .values()
                .map(|graph| graph.nodes.len())
                .sum::<usize>()
                > limits.nodes
            || self.entries.len() > limits.declarations
            || self.variables.len() > limits.declarations
            || self
                .bindings
                .len()
                .saturating_add(self.required_bindings.len())
                > limits.declarations
        {
            return Err("compiled program structure exceeds definition bounds".into());
        }
        let mut pins = 0usize;
        let mut bytes = self
            .types
            .values()
            .map(|decl| match decl {
                crate::CompiledTypeDeclaration::Array { .. } => {
                    std::mem::size_of::<crate::CompiledTypeDeclaration>()
                }
                crate::CompiledTypeDeclaration::Struct { fields } => fields
                    .values()
                    .map(|field| {
                        field
                            .name
                            .len()
                            .saturating_add(std::mem::size_of::<crate::CompiledStructField>())
                    })
                    .fold(0usize, usize::saturating_add),
                crate::CompiledTypeDeclaration::Enum { variants } => variants
                    .values()
                    .map(|name| name.len().saturating_add(32))
                    .fold(0usize, usize::saturating_add),
            })
            .fold(0usize, usize::saturating_add);
        bytes = bytes
            .checked_add(self.type_source_bytes()?)
            .ok_or("compiled type source budget overflow")?;
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                crate::validate_collection_node(&self.types, &self.entries, node)?;
                for ty in node.input_types.values().chain(node.output_types.values()) {
                    if let ValueType::Typed(key) = ty
                        && !self.types.contains_key(key)
                    {
                        return Err("graph references unknown named type".into());
                    }
                }
                if let crate::NodeKind::Const { value } = &node.kind
                    && matches!(value.value_type(), ValueType::Typed(_))
                {
                    crate::validate_typed_value(
                        &self.types,
                        &value.value_type(),
                        value,
                        Default::default(),
                    )?;
                }
                pins = pins
                    .saturating_add(node.input_types.len())
                    .saturating_add(node.output_types.len());
                bytes = bytes
                    .saturating_add(node.id.len())
                    .saturating_add(node.label.as_ref().map_or(0, String::len));
                for key in node.input_types.keys().chain(node.output_types.keys()) {
                    bytes = bytes.saturating_add(key.len());
                }
                if let crate::NodeKind::Const { value } = &node.kind {
                    crate::visit_value(value, Default::default(), |value| {
                        if matches!(value, Value::Bytes(_)) {
                            return Err("compiled constants cannot contain runtime Bytes".into());
                        }
                        Ok(())
                    })?;
                    if crate::run_support::value_bytes(value) > 1024 * 1024 {
                        return Err("compiled constant exceeds single-value budget".into());
                    }
                    bytes = bytes.saturating_add(crate::run_support::value_bytes(value));
                }
            }
        }
        if pins > limits.ports || bytes > limits.text_bytes {
            return Err("compiled graph metadata exceeds pin/text budgets".into());
        }
        for (graph, locals) in &self.locals {
            if !self.graphs.contains_key(graph) || locals.len() > 256 {
                return Err("local declaration graph/budget invalid".into());
            }
            let mut names = std::collections::BTreeSet::new();
            for (id, local) in locals {
                if *id != local.id
                    || local.name.trim().is_empty()
                    || local.name.len() > 1024
                    || !names.insert(&local.name)
                    || !local.data_type.can_cast_from(&local.default.value_type())
                {
                    return Err("local declaration identity/type/name invalid".into());
                }
                crate::visit_value(&local.default, Default::default(), |value| {
                    if matches!(
                        value,
                        Value::Handle(_) | Value::Resource(_) | Value::Object(_) | Value::Bytes(_)
                    ) {
                        return Err("local defaults cannot contain runtime references".into());
                    }
                    Ok(())
                })?;
                if matches!(local.data_type, ValueType::Typed(_)) {
                    crate::validate_typed_value(
                        &self.types,
                        &local.data_type,
                        &local.default,
                        Default::default(),
                    )?;
                }
                bytes = bytes
                    .saturating_add(local.name.len())
                    .saturating_add(crate::run_support::value_bytes(&local.default));
            }
        }
        for (graph, nodes) in &self.graphs {
            for node in nodes.nodes.values() {
                match &node.kind {
                    crate::NodeKind::GetLocal { variable, ty }
                    | crate::NodeKind::SetLocal { variable, ty }
                        if self
                            .locals
                            .get(graph)
                            .and_then(|locals| locals.get(variable))
                            .is_none_or(|local| local.data_type != *ty) =>
                    {
                        return Err("node references undeclared/current-graph local".into());
                    }
                    _ => {}
                }
            }
        }
        for (id, (ty, value)) in &self.variables {
            if matches!(ty, ValueType::Typed(_)) {
                crate::validate_typed_value(&self.types, ty, value, Default::default())?;
            }
            let pending_binding = value == &Value::None
                && self
                    .variable_bindings
                    .get(id)
                    .and_then(|binding| {
                        self.bindings
                            .get(binding)
                            .map(|binding| match binding {
                                CompiledBinding::Resource(_) => ValueType::Resource,
                                CompiledBinding::Local(_) => ValueType::Handle,
                            })
                            .or_else(|| {
                                self.required_bindings
                                    .get(binding)
                                    .map(|binding| match binding {
                                        crate::CompiledBindingRequirement::Resource { .. } => {
                                            ValueType::Resource
                                        }
                                        crate::CompiledBindingRequirement::Local { .. } => {
                                            ValueType::Handle
                                        }
                                    })
                            })
                    })
                    .is_some_and(|binding| ty.can_cast_from(&binding));
            crate::visit_value(value, Default::default(), |value| {
                if matches!(value, Value::Bytes(_)) {
                    return Err("compiled variable defaults cannot contain runtime Bytes".into());
                }
                Ok(())
            })?;
            if crate::run_support::value_bytes(value) > 1024 * 1024
                || !pending_binding
                    && !(*ty == ValueType::Bytes && *value == Value::None)
                    && !ty.can_cast_from(&value.value_type())
            {
                return Err("compiled variable default has invalid type or size".into());
            }
        }
        for entry in self.entries.values() {
            let graph = self
                .graphs
                .get(&entry.graph)
                .ok_or("compiled entry graph is missing")?;
            if !graph.nodes.contains_key(&entry.node) {
                return Err("compiled entry node is missing".into());
            }
            for ports in [&entry.inputs, &entry.outputs] {
                let mut ids = std::collections::BTreeSet::new();
                let mut names = std::collections::BTreeSet::new();
                if ports.len() > 256
                    || ports.iter().any(|port| {
                        port.name.is_empty()
                            || port.name.len() > 1024
                            || !ids.insert(port.id)
                            || !names.insert(&port.name)
                    })
                {
                    return Err("entry port declaration is invalid".into());
                }
            }
        }
        for ((graph, node), source) in &self.sources.nodes {
            if !self
                .graphs
                .get(graph)
                .is_some_and(|graph| graph.nodes.contains_key(node))
                || source.graph != *graph
                || source.owner != self.owner
            {
                return Err("node source map has a foreign identity".into());
            }
        }
        for ((graph, node, pin), source) in &self.sources.pins {
            if !self
                .graphs
                .get(graph)
                .and_then(|graph| graph.nodes.get(node))
                .is_some_and(|node| {
                    node.input_types.contains_key(pin)
                        || node.output_types.contains_key(pin)
                        || node.kind.has_execution_output(pin)
                        || node.kind.has_control_input(pin)
                        || node.kind.has_execution_input() && (pin == "exec" || pin == "in")
                })
                || source.graph != *graph
                || source.owner != self.owner
            {
                return Err("pin source map has a foreign identity".into());
            }
        }
        if self.event_schemas.len() > limits.declarations
            || self.handlers.len() > limits.declarations
        {
            return Err("program event/handler declaration budget exhausted".into());
        }
        let mut event_ports = 0usize;
        for ports in self.event_schemas.values() {
            event_ports = event_ports.saturating_add(ports.len());
            let mut ids = std::collections::BTreeSet::new();
            let mut names = std::collections::BTreeSet::new();
            if ports.len() > 256
                || ports.iter().any(|port| {
                    port.name.is_empty()
                        || port.name.len() > 1024
                        || !ids.insert(port.id)
                        || !names.insert(&port.name)
                })
            {
                return Err("event signature is invalid".into());
            }
        }
        if event_ports > limits.ports {
            return Err("program event port budget exhausted".into());
        }
        for event in &self.public_events {
            if !self.event_schemas.contains_key(event) {
                return Err("public event has no signature".into());
            }
        }
        for handler in &self.handlers {
            let entry = self
                .entries
                .get(&handler.entry)
                .ok_or("handler entry is undeclared")?;
            let event = self
                .event_schemas
                .get(&handler.event)
                .ok_or("handler event is undeclared")?;
            if &entry.inputs != event {
                return Err("handler signature differs from the frozen event".into());
            }
        }
        if self
            .imports
            .len()
            .saturating_add(self.import_templates.len())
            .saturating_add(self.public_interfaces.len())
            > limits.declarations
        {
            return Err("public declaration budget exhausted".into());
        }
        for (id, public) in &self.public_interfaces {
            public.signature.validate().map_err(|e| e.to_string())?;
            let q = public.signature.qualified;
            if q.export != *id
                || q.project != self.owner.project
                || q.owner_asset != self.owner.resource
                || q.definition != self.owner.definition
            {
                return Err("public export qualified identity mismatch".into());
            }
            match &public.implementation {
                CompiledPublicImplementation::Property { variable } => {
                    if public.signature.kind != blueprint_definition::InterfaceKind::Property
                        || self.variables.get(variable).map(|v| v.0.clone())
                            != Some(
                                self.signature_type(
                                    &public.signature,
                                    &public.signature.outputs[0],
                                )?,
                            )
                    {
                        return Err("public property implementation mismatch".into());
                    }
                }
                CompiledPublicImplementation::Entry { entry } => {
                    let e = self.entries.get(entry).ok_or("public entry missing")?;
                    if !matches!(
                        public.signature.kind,
                        blueprint_definition::InterfaceKind::Command
                            | blueprint_definition::InterfaceKind::Function
                            | blueprint_definition::InterfaceKind::Task
                    ) || *entry
                        != if public.signature.kind == blueprint_definition::InterfaceKind::Task {
                            EntryKey::Task(*id)
                        } else {
                            EntryKey::Function(*id)
                        }
                        || !self.public_ports_match(
                            &public.signature,
                            &public.signature.inputs,
                            &e.inputs,
                        )?
                        || !self.public_ports_match(
                            &public.signature,
                            &public.signature.outputs,
                            &e.outputs,
                        )?
                    {
                        return Err("public entry implementation mismatch".into());
                    }
                }
                CompiledPublicImplementation::Event { event, port_map } => {
                    let ports = self
                        .event_schemas
                        .get(event)
                        .ok_or("public event missing")?;
                    if public.signature.kind != blueprint_definition::InterfaceKind::Event
                        || port_map.len() != public.signature.inputs.len()
                        || ports.len() != port_map.len()
                        || public.signature.inputs.iter().any(|p| {
                            port_map
                                .get(&p.id)
                                .and_then(|id| ports.iter().find(|v| v.id == *id))
                                .is_none_or(|v| {
                                    v.name != p.name
                                        || Some(v.ty.clone())
                                            != self.signature_type(&public.signature, p).ok()
                                })
                        })
                    {
                        return Err("public event implementation mismatch".into());
                    }
                }
            }
        }
        for import in self.imports.values() {
            import.signature.validate().map_err(|e| e.to_string())?;
            if import.resource.project != import.signature.qualified.project
                || import.resource.resource != import.signature.qualified.owner_asset
            {
                return Err("public import frozen source mismatch".into());
            }
            bytes = bytes.saturating_add(import.signature.text_bytes());
        }
        for (id, template) in &self.import_templates {
            template
                .signature
                .validate()
                .map_err(|error| error.to_string())?;
            if self.imports.contains_key(id)
                || !self.required_bindings.contains_key(&template.binding)
                || !self.import_signatures.contains_key(id)
            {
                return Err("formal import lacks static binding/resolved contract or duplicates concrete import".into());
            }
            bytes = bytes.saturating_add(template.signature.text_bytes());
        }
        for (id, signature) in &self.public_signatures {
            let raw = &self
                .public_interfaces
                .get(id)
                .ok_or("resolved public signature has no declaration")?
                .signature;
            self.validate_resolved_signature(raw, signature)?;
        }
        for (id, signature) in &self.import_signatures {
            self.validate_resolved_signature(
                self.import_signature(id)
                    .ok_or("resolved import has no declaration")?,
                signature,
            )?;
        }
        if bytes > limits.text_bytes {
            return Err("public interface metadata exceeds text budget".into());
        }
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                let (id, mode) = match &node.kind {
                    crate::NodeKind::PublicCall { import, .. } => (*import, 0),
                    crate::NodeKind::GetPublicProperty { import, .. } => (*import, 1),
                    crate::NodeKind::SubscribePublicSignal { import, .. } => (*import, 2),
                    _ => continue,
                };
                let signature = self
                    .import_signature(&id)
                    .ok_or("node public import missing")?;
                let expected_inputs: BTreeMap<_, _> = signature
                    .inputs
                    .iter()
                    .map(|p| Ok((p.id.to_string(), self.signature_type(signature, p)?)))
                    .collect::<Result<_, String>>()?;
                let expected_outputs: BTreeMap<_, _> = signature
                    .outputs
                    .iter()
                    .map(|p| Ok((p.id.to_string(), self.signature_type(signature, p)?)))
                    .collect::<Result<_, String>>()?;
                match (&node.kind, mode) {
                    (
                        crate::NodeKind::PublicCall {
                            inputs, outputs, ..
                        },
                        0,
                    ) => {
                        let mut expected = expected_inputs;
                        expected.insert("target".into(), ValueType::Handle);
                        let expected_out =
                            if signature.kind == blueprint_definition::InterfaceKind::Property {
                                BTreeMap::new()
                            } else {
                                expected_outputs
                            };
                        if *inputs != expected
                            || *outputs != expected_out
                            || !matches!(
                                signature.kind,
                                blueprint_definition::InterfaceKind::Command
                                    | blueprint_definition::InterfaceKind::Function
                                    | blueprint_definition::InterfaceKind::Task
                                    | blueprint_definition::InterfaceKind::Property
                            )
                        {
                            return Err("public call node signature mismatch".into());
                        }
                    }
                    (crate::NodeKind::GetPublicProperty { port, ty, .. }, 1) => {
                        if signature.kind != blueprint_definition::InterfaceKind::Property
                            || signature.outputs[0].id != *port
                            || self.signature_type(signature, &signature.outputs[0])? != *ty
                        {
                            return Err("public getter node signature mismatch".into());
                        }
                    }
                    (crate::NodeKind::SubscribePublicSignal { event, .. }, 2) => {
                        let e = self
                            .event_schemas
                            .get(event)
                            .ok_or("signal receiver missing")?;
                        if signature.kind != blueprint_definition::InterfaceKind::Event
                            || signature.inputs.len() != e.len()
                            || signature.inputs.iter().zip(e).any(|(p, e)| {
                                p.name != e.name
                                    || Some(e.ty.clone()) != self.signature_type(signature, p).ok()
                            })
                        {
                            return Err("signal receiver signature mismatch".into());
                        }
                    }
                    _ => return Err("invalid public node".into()),
                }
            }
        }
        for ((graph, node, pin), (qualified, port)) in &self.sources.public_ports {
            if !self
                .sources
                .pins
                .contains_key(&(*graph, node.clone(), pin.clone()))
                || !self
                    .imports
                    .values()
                    .map(|value| &value.signature)
                    .chain(self.import_templates.values().map(|value| &value.signature))
                    .any(|signature| {
                        signature.qualified == *qualified
                            && signature
                                .inputs
                                .iter()
                                .chain(&signature.outputs)
                                .any(|decl| decl.id == *port)
                    })
            {
                return Err("foreign public port source map mismatch".into());
            }
        }
        let mut specs = std::collections::BTreeSet::new();
        for spec in &self.required_specs {
            spec.validate()?;
            if !specs.insert(spec.operation) {
                return Err("host operation is declared more than once".into());
            }
        }
        for (variable, binding) in &self.variable_bindings {
            if !self.variables.contains_key(variable)
                || !(self.bindings.contains_key(binding)
                    || self.required_bindings.contains_key(binding))
            {
                return Err("variable initial binding is undeclared".into());
            }
        }
        self.validate_library_error_branches()?;
        Ok(())
    }
    /// Shared compiler/runtime protection for branch-exclusive captured results.
    /// A three-state flow analysis tracks the most recent visit of each call,
    /// rather than accepting a branch merely because it was visited in an older
    /// loop iteration. Every entry starts without an available result.
    pub fn validate_library_error_branches(&self) -> Result<(), String> {
        let limits = blueprint_definition::DefinitionLimits::default();
        if self.graphs.len() > limits.graphs
            || self.entries.len() > limits.declarations
            || self.required_library_calls.len() > 256
        {
            return Err("library capture validation exceeds structure budget".into());
        }
        let mut work = 0usize;
        for (id, graph) in &self.graphs {
            let roots = self
                .entries
                .values()
                .filter(|entry| entry.graph == *id)
                .map(|entry| {
                    (
                        entry.node.as_str(),
                        CaptureReturnSchema::Entry(&entry.outputs),
                    )
                });
            validate_library_error_graph(self, graph, roots, 0, &mut work)?;
        }
        Ok(())
    }
    pub fn new(owner: SourceOwner) -> Self {
        Self {
            owner,
            definition_source: None,
            types: Default::default(),
            library_type_sources: Default::default(),
            locals: Default::default(),
            required_bindings: Default::default(),
            public_signatures: Default::default(),
            import_signatures: Default::default(),
            import_templates: Default::default(),
            graphs: BTreeMap::new(),
            entries: BTreeMap::new(),
            function_purities: BTreeMap::new(),
            sources: SourceMap::default(),
            variables: BTreeMap::new(),
            handlers: Vec::new(),
            event_schemas: BTreeMap::new(),
            public_interfaces: BTreeMap::new(),
            imports: BTreeMap::new(),
            public_events: std::collections::BTreeSet::new(),
            startup: Vec::new(),
            required_specs: Vec::new(),
            required_library_calls: Vec::new(),
            variable_bindings: BTreeMap::new(),
            bindings: BTreeMap::new(),
        }
    }
}

