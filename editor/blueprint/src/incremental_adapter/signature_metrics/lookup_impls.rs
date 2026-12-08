//! SignatureLookup 接口实现与选择源上限估算辅助。

use super::*;

impl SignatureLookup for SignatureMetrics {
    fn entry_parameters(
        &self,
        graph: GraphId,
        node: NodeId,
    ) -> Result<Option<&[blueprint_definition::PortDeclaration]>, DefinitionError> {
        match self.entries.get(&(graph, node)) {
            Some(entry) => entry.proof.resolve(
                entry
                    .first
                    .map(|index| self.base.definition().events[index].parameters.as_slice()),
            ),
            None => Ok(None),
        }
    }
    fn interface(&self, id: blueprint_definition::ExportId) -> Option<&InterfaceDeclaration> {
        Some(&self.base.definition().interfaces[*self.interfaces.get(&id)?])
    }
    fn local(
        &self,
        graph: GraphId,
        id: blueprint_definition::LocalVariableId,
    ) -> Option<&blueprint_definition::LocalVariableDeclaration> {
        let (g, i) = self.locals.get(&(graph, id))?;
        Some(&self.base.definition().graphs[*g].locals[*i])
    }
    fn variable(&self, id: blueprint_definition::VariableId) -> Option<&VariableDeclaration> {
        Some(&self.base.definition().variables[*self.variables.get(&id)?])
    }
    fn binding(
        &self,
        id: blueprint_definition::BindingId,
    ) -> Option<&blueprint_definition::BindingDeclaration> {
        Some(&self.base.definition().bindings[*self.bindings.get(&id)?])
    }
    fn parameter(
        &self,
        graph: GraphId,
        id: blueprint_definition::PortId,
    ) -> Option<&blueprint_definition::PortDeclaration> {
        let (location, index) = self.parameters.get(&(graph, id))?;
        Some(&location.get(self.base.definition())[*index])
    }
    fn event(
        &self,
        id: blueprint_definition::EventId,
    ) -> Option<&blueprint_definition::EventDeclaration> {
        Some(&self.base.definition().events[*self.events.get(&id)?])
    }
    fn public_import(
        &self,
        id: blueprint_definition::ImportId,
    ) -> Option<&blueprint_definition::InterfaceImport> {
        Some(&self.base.definition().imports[*self.imports.get(&id)?])
    }
    fn type_declaration(
        &self,
        ty: PinType,
    ) -> Result<&blueprint_definition::TypeDeclaration, DefinitionError> {
        let key = TypeAddress::of(ty).ok_or_else(|| invalid_source("nominal type required"))?;
        let location = self
            .types
            .get(&key)
            .ok_or_else(|| invalid_source("nominal type missing from its exact source"))?
            .as_ref()
            .map_err(Clone::clone)?;
        Ok(location.get(self.base.definition()))
    }
    fn struct_field(
        &self,
        ty: PinType,
        field: blueprint_definition::FieldId,
    ) -> Result<&blueprint_definition::StructFieldDeclaration, DefinitionError> {
        let key = TypeAddress::of(ty).ok_or_else(|| invalid_source("nominal type required"))?;
        let index = self.fields.get(&(key, field)).ok_or_else(|| {
            invalid_source("node symbol is missing or belongs to another definition")
        })?;
        let blueprint_definition::TypeDeclarationKind::Struct { fields } =
            &self.type_declaration(ty)?.body
        else {
            return Err(invalid_source("struct type required"));
        };
        Ok(&fields[*index])
    }
    fn has_enum_variant(
        &self,
        ty: PinType,
        variant: blueprint_definition::VariantId,
    ) -> Result<bool, DefinitionError> {
        let key = TypeAddress::of(ty).ok_or_else(|| invalid_source("nominal type required"))?;
        self.type_declaration(ty)?;
        Ok(self.variants.contains_key(&(key, variant)))
    }
    fn library_callable(
        &self,
        property: &blueprint_definition::LibraryCallProperty,
    ) -> Result<
        (
            &blueprint_definition::LibraryImport,
            &blueprint_definition::function_library::CallableSpec,
            &blueprint_definition::function_library::ExactCallableRef,
        ),
        DefinitionError,
    > {
        let import = property.import.ok_or_else(|| {
            invalid_source("library call is unselected or references a missing import")
        })?;
        let functions = self.callables.get(&import).ok_or_else(|| {
            invalid_source("library call is unselected or references a missing import")
        })?;
        let (i, f, r) = functions
            .get(property.function_id.as_str())
            .ok_or_else(|| invalid_source("library function is absent from retained contract"))?;
        let r = r.ok_or_else(|| {
            invalid_source("library function has no exact implementation reference")
        })?;

        let import = &self.base.definition().library_imports[*i];
        Ok((import, &import.library.functions[*f], &import.callables[r]))
    }
}

impl CurrentEntryLookup<'_> {
    pub(in super::super) fn matches_base(&self, base: &Arc<Base>) -> bool {
        self.cache.matches_base(base)
    }
    pub(in super::super) fn belongs_to(&self, graph: GraphId, node: NodeId) -> bool {
        self.graph == graph && self.node == Some(node)
    }
    pub(in super::super) fn recipe<'a>(
        &'a self,
        graph: GraphId,
        node: SignatureNodeView<'a>,
    ) -> Result<SignatureRecipe<'a>, DefinitionError> {
        if !self.belongs_to(graph, node.id) {
            return Err(invalid_source(
                "current entry lookup belongs to another target",
            ));
        }
        blueprint_definition::node_pin_layout_recipe_from_resolved(
            self,
            graph,
            node,
            self.cache.hosts.as_ref(),
        )
    }
    pub(in super::super) fn shape(
        &self,
        graph: GraphId,
        node: SignatureNodeView<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        let recipe = self.recipe(graph, node)?;
        self.measured_recipe(&recipe)
    }
    pub(in super::super) fn measured_recipe(
        &self,
        recipe: &SignatureRecipe<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        recipe.shape_upper(&|source: SignatureSlice<'_>| {
            self.inline
                .and_then(|s| s.headers.as_ref())
                .and_then(|h| h.signatures.proof(source))
                .map(Ok)
                .unwrap_or_else(|| {
                    self.cache.measured_slice(source).or_else(|err| {
                        self.inline
                            .and_then(|w| w.library_epoch.as_ref())
                            .map_or(Err(err), |epoch| epoch.baseline.measured_slice(source))
                    })
                })
        })
    }
    /// Called only after the ordinary signature emission reservation. Entry
    /// membership can disappear on delete, but a restored parameterized node
    /// cannot silently adopt the cold after-image's empty entry signature.
    pub(in super::super) fn validate_node_signature(
        &self,
        graph: GraphId,
        node: &NodeData,
    ) -> Result<(), DefinitionError> {
        if !self.belongs_to(graph, node.id) {
            return Err(invalid_source(
                "current entry lookup belongs to another target",
            ));
        }
        if !node.template.has_dynamic_signature() {
            return Ok(());
        }
        let expected = self.recipe(graph, node.into())?.emit()?;
        let matches = if node.template == NodeTemplate::BeginPlay && node.dynamic_pins.is_empty() {
            !expected.iter().any(|pin| pin.port.is_some())
        } else {
            node.dynamic_pins == expected
        };
        if !matches {
            return Err(invalid_source("current node signature needs rebind"));
        }
        Ok(())
    }
    pub(in super::super) fn row_lookup(
        &self,
        property: &NodeProperty,
    ) -> Result<crate::node_row_source::RowSignatureLookup<'_>, ProjectCommandError> {
        let cached = self.cache.row_lookup(property)?;
        Ok(crate::node_row_source::RowSignatureLookup {
            lookup: self,
            source_work: cached.source_work,
            source_temporary: cached.source_temporary,
        })
    }
}
impl SignatureLookup for CurrentEntryLookup<'_> {
    fn entry_parameters(
        &self,
        graph: GraphId,
        node: NodeId,
    ) -> Result<Option<&[blueprint_definition::PortDeclaration]>, DefinitionError> {
        if !self.belongs_to(graph, node) {
            return Err(invalid_source(
                "current entry lookup belongs to another target",
            ));
        }
        self.proof.resolve(self.first)
    }
    fn interface(&self, id: blueprint_definition::ExportId) -> Option<&InterfaceDeclaration> {
        if let Some(w) = self.inline {
            return w.headers.as_ref()?.signatures.interface(w, id);
        }
        self.cache.interface(id)
    }
    fn local(
        &self,
        graph: GraphId,
        id: blueprint_definition::LocalVariableId,
    ) -> Option<&blueprint_definition::LocalVariableDeclaration> {
        if let Some(w) = self.inline {
            let g = w.headers.as_ref()?.graphs.get(&graph)?;
            return Some(g.locals.get(&id)?.read(g.source.map_or(&[][..], |i| {
                w.base.document.definition().graphs[i].locals.as_slice()
            })));
        }
        self.cache.local(graph, id)
    }
    fn variable(&self, id: blueprint_definition::VariableId) -> Option<&VariableDeclaration> {
        if let Some(w) = self.inline {
            return w.variables.get(&id);
        }
        self.cache.variable(id)
    }
    fn binding(
        &self,
        id: blueprint_definition::BindingId,
    ) -> Option<&blueprint_definition::BindingDeclaration> {
        if let Some(w) = self.inline {
            return Some(
                w.headers
                    .as_ref()?
                    .bindings
                    .get(&id)?
                    .read(&w.base.document.definition().bindings),
            );
        }
        self.cache.binding(id)
    }
    fn parameter(
        &self,
        graph: GraphId,
        id: blueprint_definition::PortId,
    ) -> Option<&blueprint_definition::PortDeclaration> {
        if let Some(w) = self.inline {
            return w.headers.as_ref()?.signatures.parameter(w, graph, id);
        }
        if graph == self.graph
            && let Some(port) = self
                .first
                .and_then(|ports| ports.iter().find(|port| port.id == id))
        {
            return Some(port);
        }
        if self.current_membership
            && self
                .cache
                .parameters
                .get(&(graph, id))
                .is_some_and(|(source, _)| matches!(source, PortLocator::Event(_)))
        {
            return None;
        }
        self.cache.parameter(graph, id)
    }
    fn event(
        &self,
        id: blueprint_definition::EventId,
    ) -> Option<&blueprint_definition::EventDeclaration> {
        if let Some(w) = self.inline {
            return w.headers.as_ref()?.signatures.event(w, id);
        }
        self.cache.event(id)
    }
    fn public_import(
        &self,
        id: blueprint_definition::ImportId,
    ) -> Option<&blueprint_definition::InterfaceImport> {
        self.cache.public_import(id)
    }
    fn type_declaration(
        &self,
        ty: PinType,
    ) -> Result<&blueprint_definition::TypeDeclaration, DefinitionError> {
        self.cache.type_declaration(ty)
    }
    fn struct_field(
        &self,
        ty: PinType,
        field: blueprint_definition::FieldId,
    ) -> Result<&blueprint_definition::StructFieldDeclaration, DefinitionError> {
        self.cache.struct_field(ty, field)
    }
    fn has_enum_variant(
        &self,
        ty: PinType,
        variant: blueprint_definition::VariantId,
    ) -> Result<bool, DefinitionError> {
        self.cache.has_enum_variant(ty, variant)
    }
    fn library_callable(
        &self,
        property: &blueprint_definition::LibraryCallProperty,
    ) -> Result<
        (
            &blueprint_definition::LibraryImport,
            &blueprint_definition::function_library::CallableSpec,
            &blueprint_definition::function_library::ExactCallableRef,
        ),
        DefinitionError,
    > {
        self.cache.library_callable(property)
    }
}


pub(super) fn selection_source_upper(
    definition: &BlueprintDefinition,
    hosts: &[blueprint::HostOperationSpec],
) -> (
    Result<u64, ProjectCommandError>,
    Result<u64, ProjectCommandError>,
) {
    let mut count = 0u64;
    let mut labels = 0u64;
    let mut overflow = false;
    let mut add = |bytes: usize| match (count.checked_add(1), labels.checked_add(bytes as u64)) {
        (Some(c), Some(l)) => {
            count = c;
            labels = l
        }
        _ => overflow = true,
    };
    for value in &definition.variables {
        add(value.name.len());
    }
    for value in &definition.bindings {
        add(value.name.len());
    }
    for value in &definition.events {
        add(value.name.len());
        for port in &value.parameters {
            add(value.name.len() + port.name.len() + 3);
        }
    }
    for value in &definition.interfaces {
        add(value.name.len());
        for port in value.inputs.iter().chain(&value.outputs) {
            add(value.name.len() + port.name.len() + 3);
        }
    }
    for graph in &definition.graphs {
        for local in &graph.locals {
            add(local.name.len());
        }
    }
    pub(super) fn ty(value: &TypeDeclaration, prefix: usize, add: &mut impl FnMut(usize)) {
        add(prefix + value.name.len() + 3);
        match &value.body {
            TypeDeclarationKind::Struct { fields } => {
                for f in fields {
                    add(f.name.len());
                }
            }
            TypeDeclarationKind::Enum { variants } => {
                for v in variants {
                    add(v.name.len());
                }
            }
            _ => {}
        }
    }
    for value in &definition.types {
        ty(value, 0, &mut add);
    }
    for library in &definition.library_imports {
        for value in &library.library.types {
            ty(value, library.library.name.len(), &mut add);
        }
    }
    for import in &definition.imports {
        add(import.name.len());
        for value in &import.signature.required_types {
            ty(value, import.name.len(), &mut add);
        }
        for library in &import.signature.required_library_types {
            for value in &library.library.types {
                ty(
                    value,
                    import.name.len() + library.library.name.len() + 3,
                    &mut add,
                );
            }
        }
    }
    for host in hosts {
        add(host.operation.identifier().len() + 24);
    }
    drop(add);
    let error = || super::invalid("signature selector source upper overflow");
    if overflow {
        return (Err(error()), Err(error()));
    }
    // Static scalar/null/mode choices belong to this closed Inspector grammar;
    // 32KiB is its fixed envelope. Variable choices pay actual source names and
    // typed Reference/PinType object slots, including sparse first BTree nodes.
    let one = choice_native_unit();
    let native = count
        .checked_mul(one)
        .and_then(|n| labels.checked_mul(4).and_then(|l| n.checked_add(l)))
        .and_then(|n| n.checked_add(32768))
        .ok_or_else(error);
    let work = count
        .checked_mul(4096)
        .and_then(|n| labels.checked_mul(8).and_then(|l| n.checked_add(l)))
        .and_then(|n| n.checked_add(32768))
        .ok_or_else(error);
    (native, work)
}

/// Existing Inspector representation of one populated typed choice.
pub(in super::super) fn choice_native_unit() -> u64 {
    let tree = (11
        * (size_of::<cell_semantics::SemanticName>() + size_of::<cell_semantics::SemanticValue>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    tree * 3 + 8 * size_of::<cell_semantics::SemanticValue>() as u64 + 4096
}
