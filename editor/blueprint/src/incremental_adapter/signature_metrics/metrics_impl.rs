//! SignatureMetrics 与 CurrentEntryLookup 的签名解析、增量更新与内存记账实现。

use super::*;

impl<'a> CurrentEntryLookup<'a> {
    pub(in super::super) fn prospective(w: &'a Working, graph: GraphId) -> Result<Self, ProjectCommandError> {
        if !w
            .headers
            .as_ref()
            .is_some_and(|h| h.graphs.get(&graph).is_some())
        {
            return Err(invalid("prospective graph absent"));
        }
        Ok(Self {
            inline: Some(w),
            cache: w
                .signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("prospective signature sources absent"))?,
            graph,
            node: None,
            first: None,
            proof: EntrySignatureContract::check(std::iter::empty()),
            current_membership: true,
        })
    }
    pub(in super::super) fn from_inline(
        w: &'a Working,
        graph: GraphId,
        id: NodeId,
        template: NodeTemplate,
    ) -> Result<Self, ProjectCommandError> {
        let source = w
            .headers
            .as_ref()
            .ok_or_else(|| invalid("current Definition signature source absent"))?;
        let cache = w
            .signature_metrics
            .as_ref()
            .ok_or_else(|| invalid("current frozen type source absent"))?;
        let mut first = None;
        if template == NodeTemplate::BeginPlay {
            w.current_members
                .visit_entry_event_sources(graph, id, |event| {
                    let actual = source
                        .signatures
                        .event(w, event.id)
                        .ok_or_else(|| invalid("event signature source missing"))?;
                    let ports = actual.parameters.as_slice();
                    if first.is_some_and(|p| p != ports) {
                        return Err(invalid("conflicting entry parameter contracts"));
                    }
                    first.get_or_insert(ports);
                    Ok(())
                })?;
        }
        Ok(Self {
            inline: Some(w),
            cache,
            graph,
            node: Some(id),
            first,
            proof: EntrySignatureContract::check(first.into_iter()),
            current_membership: true,
        })
    }
}
impl SignatureMetrics {
    /// Current-root source visitor. It walks borrowed declarations once and
    /// never constructs an EventId Vec/BTree before the caller's typed upper.
    pub(in super::super) fn with_current_source_visit<'a>(
        &'a self,
        graph: GraphId,
        node: NodeId,
        parameter: Option<blueprint_definition::PortId>,
        visit: impl FnOnce(
            &mut dyn FnMut(&EventDeclaration) -> Result<(), ProjectCommandError>,
        ) -> Result<(), ProjectCommandError>,
    ) -> Result<CurrentEntryLookup<'a>, ProjectCommandError> {
        let mut first: Option<&'a [blueprint_definition::PortDeclaration]> = None;
        visit(&mut |source| {
            let retained = self.event(source.id).ok_or_else(|| {
                super::invalid("current event source missing from immutable signature owner")
            })?;
            if retained.parameters != source.parameters {
                return Err(super::invalid(
                    "current signature declaration source differs",
                ));
            }
            let ports = match parameter {
                Some(port) => retained
                    .parameters
                    .iter()
                    .find(|p| p.id == port)
                    .map(std::slice::from_ref),
                None => Some(retained.parameters.as_slice()),
            };
            if let Some(ports) = ports {
                if let Some(original) = first {
                    EntrySignatureContract::check([original, ports].into_iter())
                        .resolve(Some(original))
                        .map_err(|e| super::invalid(e.to_string()))?;
                } else {
                    first = Some(ports);
                }
            }
            Ok(())
        })?;
        let proof = EntrySignatureContract::check(first.into_iter());
        proof
            .resolve(first)
            .map_err(|e| super::invalid(e.to_string()))?;
        Ok(CurrentEntryLookup {
            inline: None,
            cache: self,
            graph,
            node: Some(node),
            first,
            proof,
            current_membership: true,
        })
    }
    /// The caller supplies the actual current/restored entry's EventIds in
    /// 每次结构访问/索引 append/owner 分配均先调用原 preparation reserve。
    /// full open 与来源替换重建；公共字段更新保留同一 Base，不能重新扫描来源。
    #[cfg(test)]
    pub(in super::super) fn cold_from_base(
        base: Arc<Base>,
        hosts: Arc<ResolvedHostSignatures>,
        reserve: &mut Reserve<'_>,
    ) -> Result<Arc<Self>, ProjectCommandError> {
        Self::cold_from_source(SignatureSource::baseline(base), hosts, reserve)
    }
    #[cfg(test)]
    pub(in super::super) fn with_current_entry_events(
        &self,
        graph: GraphId,
        node: NodeId,
        events: impl Clone + Iterator<Item = blueprint_definition::EventId>,
    ) -> Result<CurrentEntryLookup<'_>, DefinitionError> {
        for event in events.clone() {
            if self.event(event).is_none() {
                return Err(invalid_source("current entry event source is missing"));
            }
        }
        let parameters = |id| {
            self.event(id)
                .expect("checked immutable current entry event source")
                .parameters
                .as_slice()
        };
        let first = events.clone().next().map(parameters);
        let proof = EntrySignatureContract::check(events.map(parameters));
        proof.resolve(first)?;
        Ok(CurrentEntryLookup {
            inline: None,
            cache: self,
            graph,
            node: Some(node),
            first,
            proof,
            current_membership: false,
        })
    }
    #[cfg(test)]
    pub(in super::super) fn with_current_parameter_events(
        &self,
        graph: GraphId,
        node: NodeId,
        port: blueprint_definition::PortId,
        events: impl Clone + Iterator<Item = blueprint_definition::EventId>,
    ) -> Result<CurrentEntryLookup<'_>, DefinitionError> {
        for event in events.clone() {
            if self.event(event).is_none() {
                return Err(invalid_source("current parameter event source is missing"));
            }
        }
        let parameter = |id| {
            self.event(id)
                .expect("checked immutable current parameter event source")
                .parameters
                .iter()
                .find(|candidate| candidate.id == port)
                .map(std::slice::from_ref)
        };
        let first = events.clone().find_map(parameter);
        let proof = EntrySignatureContract::check(events.filter_map(parameter));
        proof.resolve(first)?;
        Ok(CurrentEntryLookup {
            inline: None,
            cache: self,
            graph,
            node: Some(node),
            first,
            proof,
            current_membership: false,
        })
    }
    pub(in super::super) fn cold_from_source(
        base: SignatureSource,
        hosts: Arc<ResolvedHostSignatures>,
        reserve: &mut Reserve<'_>,
    ) -> Result<Arc<Self>, ProjectCommandError> {
        if !base.same(&hosts.base) {
            return Err(super::invalid(
                "Host signature lease belongs to another author source",
            ));
        }
        reserve(SignatureCacheCharge {
            owner_native: size_of::<Self>() + 2 * size_of::<usize>(),
            ..Default::default()
        })?;
        let mut result = Self {
            base,
            hosts,
            interfaces: BTreeMap::new(),
            locals: BTreeMap::new(),
            variables: BTreeMap::new(),
            bindings: BTreeMap::new(),
            events: BTreeMap::new(),
            imports: BTreeMap::new(),
            parameters: BTreeMap::new(),
            entries: BTreeMap::new(),
            types: BTreeMap::new(),
            fields: BTreeMap::new(),
            variants: BTreeMap::new(),
            callables: BTreeMap::new(),
            sources: BTreeMap::new(),
            source_owner_native: 0,
            selection_native: 0,
            selection_work: 0,
            type_lookup_scan_items: 0,
            type_lookup_stage_native: 0,
            max_callable_entries: 0,
            max_callable_profile_bytes: 0,
            library_creation: None,
            library_source_native: 0,
        };
        let definition = result.base.definition();
        reserve(SignatureCacheCharge {
            source_visits: definition.graphs.len()
                + definition.events.len()
                + definition.interfaces.len()
                + definition.types.len(),
            ..Default::default()
        })?;
        result.build(reserve)?;
        let selection = selection_source_upper(result.base.definition(), &result.hosts.catalog);
        result.selection_native = selection.0?;
        result.selection_work = selection.1?;
        result.library_source_native =
            node_budget::native(&result.base.definition().library_imports, true)?;
        Ok(Arc::new(result))
    }
    /// Actual immutable index cardinalities and source text widths; no library
    /// or function directory is scanned while admitting a public field.
    pub(in super::super) fn library_creation_profile(&self) -> Option<&node_budget::LibraryCreationMetrics> {
        self.library_creation.as_ref()
    }
    pub(in super::super) fn library_creation_source_native(&self) -> u64 {
        self.library_source_native
    }
    pub(in super::super) fn library_lookup_upper(
        &self,
        function_id_bytes: usize,
    ) -> Result<(u64, u64), ProjectCommandError> {
        let comparisons = |entries: usize| -> Result<u64, ProjectCommandError> {
            let mut height = 1u64;
            let mut capacity = 11usize;
            while capacity < entries {
                height = height
                    .checked_add(1)
                    .ok_or_else(|| super::invalid("lookup height overflow"))?;
                capacity = capacity.saturating_mul(6).saturating_add(5);
            }
            (height + 1)
                .checked_mul(11)
                .ok_or_else(|| super::invalid("lookup comparisons overflow"))
        };
        let outer = comparisons(self.callables.len())?
            .checked_mul((2 * size_of::<blueprint_definition::LibraryImportId>()) as u64)
            .ok_or_else(|| super::invalid("lookup identity work overflow"))?;
        let inner = comparisons(self.max_callable_entries)?
            .checked_mul(
                (function_id_bytes as u64)
                    .checked_mul(2)
                    .ok_or_else(|| super::invalid("lookup text width overflow"))?,
            )
            .ok_or_else(|| super::invalid("lookup text work overflow"))?;
        let profile = (self.max_callable_profile_bytes as u64)
            .checked_mul(2)
            .ok_or_else(|| super::invalid("lookup profile work overflow"))?;
        let headers = (size_of::<blueprint_definition::LibraryImport>()
            + size_of::<blueprint_definition::function_library::CallableSpec>()
            + size_of::<blueprint_definition::function_library::ExactCallableRef>())
            as u64;
        Ok((node_budget::sum(&[outer, inner, profile, headers])?, 0))
    }
    pub(in super::super) fn row_lookup(
        &self,
        property: &NodeProperty,
    ) -> Result<crate::node_row_source::RowSignatureLookup<'_>, ProjectCommandError> {
        let bound = match property {
            NodeProperty::LibraryCall(call)
                if call.import.is_some() && !call.function_id.is_empty() =>
            {
                self.library_lookup_upper(call.function_id.len())?
            }
            _ => (0, 0),
        };
        Ok(crate::node_row_source::RowSignatureLookup {
            lookup: self,
            source_work: bound.0,
            source_temporary: bound.1,
        })
    }
    pub(in super::super) fn host_lease(&self) -> &Arc<ResolvedHostSignatures> {
        &self.hosts
    }
    pub(in super::super) fn retained_inline_native(&self) -> usize {
        size_of::<Self>() + size_of::<ResolvedHostSignatures>() + 4 * size_of::<usize>()
    }
    pub(in super::super) fn matches_base(&self, base: &Arc<Base>) -> bool {
        Arc::ptr_eq(&self.base.base, base)
    }
    pub(in super::super) fn recipe<'a>(
        &'a self,
        graph: GraphId,
        node: SignatureNodeView<'a>,
    ) -> Result<SignatureRecipe<'a>, DefinitionError> {
        blueprint_definition::node_pin_layout_recipe_from_resolved(
            self,
            graph,
            node,
            self.hosts.as_ref(),
        )
    }
    pub(in super::super) fn static_shape(
        &self,
        node: NodeId,
        template: NodeTemplate,
        arguments: usize,
    ) -> Result<SignatureShape, DefinitionError> {
        if template.has_dynamic_signature() {
            return Err(DefinitionError::InvalidNode(node));
        }
        self.recipe_shape(&blueprint_definition::declared_pin_layout_recipe(
            template, arguments, node,
        )?)
    }
    pub(in super::super) fn library_shape_key(
        &self,
        import: blueprint_definition::LibraryImportId,
        function: &str,
        mode: LibraryErrorMode,
    ) -> Result<SignatureShape, DefinitionError> {
        let (i, f, exact) = self
            .callables
            .get(&import)
            .and_then(|v| v.get(function))
            .ok_or_else(|| {
                DefinitionError::InvalidDeclaration("library shape exact source missing".into())
            })?;
        let import = &self.base.definition().library_imports[*i];
        let spec = &import.library.functions[*f];
        let exact = &import.callables[exact.ok_or_else(|| {
            DefinitionError::InvalidDeclaration("library exact reference missing".into())
        })?];
        let recipe = blueprint_definition::library_pin_layout_recipe(import, spec, exact, mode)?;
        self.recipe_shape(&recipe)
    }
    pub(in super::super) fn mode_shape(
        &self,
        node: &NodeData,
        mode: LibraryErrorMode,
    ) -> Result<SignatureShape, DefinitionError> {
        let NodeProperty::LibraryCall(property) = &node.property else {
            return Err(DefinitionError::InvalidDeclaration(
                "error mode requires LibraryCall".into(),
            ));
        };
        let (import, spec, reference) =
            blueprint_definition::SignatureLookup::library_callable(self, property)?;
        if !crate::library_error_authoring::capture_business_eligible(spec, reference) {
            return Err(DefinitionError::InvalidDeclaration(
                "business error mode source is not eligible".into(),
            ));
        }
        let recipe = blueprint_definition::library_call_recipe_with_mode(
            import, spec, reference, property, mode,
        )?;
        self.recipe_shape(&recipe)
    }
    pub(in super::super) fn shape(
        &self,
        graph: GraphId,
        node: SignatureNodeView<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        self.recipe_shape(&self.recipe(graph, node)?)
    }
    pub(in super::super) fn recipe_shape(
        &self,
        recipe: &SignatureRecipe<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        recipe.shape_upper(&|source: SignatureSlice<'_>| self.measured_slice(source))
    }
    pub(super) fn measured_slice(
        &self,
        source: SignatureSlice<'_>,
    ) -> Result<SignatureSliceMeasure, DefinitionError> {
        let key = source.key();
        let upper = SignatureSliceKey {
            len: usize::MAX,
            ..key
        };
        self.sources
            .get(&key)
            .or_else(|| {
                self.sources
                    .range(..=upper)
                    .next_back()
                    .and_then(|(_, proof)| proof.covers(source).then_some(proof))
            })
            .cloned()
            .ok_or_else(|| {
                invalid_source("signature source was not measured in the current immutable owner")
            })
    }
    pub(super) fn source(
        &mut self,
        locator: SourceLocator,
        reserve: &mut Reserve<'_>,
    ) -> Result<(), ProjectCommandError> {
        let source = DefinitionSourceOwner {
            base: self.base.clone(),
            source: locator,
        };
        let key = source.source().key();
        if self.sources.contains_key(&key) {
            return Ok(());
        }
        charge::<SignatureSliceKey, SignatureSliceMeasure>(self.sources.len(), reserve)?;
        let with_ranges = matches!(locator, SourceLocator::Static { .. });
        let prefix_native = if with_ranges {
            SignatureSliceMeasure::prefix_native_upper(source.source().len())
                .map_err(|e| super::invalid(e.to_string()))?
        } else {
            0
        };
        let prefix_native = usize::try_from(prefix_native)
            .map_err(|_| super::invalid("signature prefix native overflow"))?;
        reserve(SignatureCacheCharge {
            source_visits: source.source().len(),
            owner_native: size_of::<DefinitionSourceOwner>()
                + 2 * size_of::<usize>()
                + prefix_native,
            ..Default::default()
        })?;
        let measured = if with_ranges {
            SignatureSliceMeasure::from_owner_with_prefixes(Arc::new(source))
        } else {
            SignatureSliceMeasure::from_owner(Arc::new(source))
        }
        .map_err(|e| super::invalid(e.to_string()))?;
        self.source_owner_native = self
            .source_owner_native
            .checked_add(size_of::<DefinitionSourceOwner>() + 2 * size_of::<usize>())
            .and_then(|v| v.checked_add(usize::try_from(measured.owned_prefix_native()).ok()?))
            .ok_or_else(|| super::invalid("signature source retained overflow"))?;
        self.sources.insert(key, measured);
        Ok(())
    }
    pub(super) fn add_type(
        &mut self,
        ty: PinType,
        locator: TypeLocator,
        reserve: &mut Reserve<'_>,
    ) -> Result<(), ProjectCommandError> {
        let address = TypeAddress::of(ty).expect("nominal address");
        if self.types.contains_key(&address) {
            return Ok(());
        }
        // 原 type_declaration 的 source/ambiguity 规则只在已付冷扫描中执行。
        reserve(SignatureCacheCharge {
            source_visits: self.type_lookup_scan_items,
            temporary_native: self.type_lookup_stage_native,
            ..Default::default()
        })?;
        let resolved = self.base.definition().type_declaration(ty);
        let value = match resolved {
            Ok(actual) if std::ptr::eq(actual, locator.get(self.base.definition())) => Ok(locator),
            Ok(_) => return Ok(()),
            Err(e) => Err(e),
        };
        charge::<TypeAddress, Result<TypeLocator, DefinitionError>>(self.types.len(), reserve)?;
        let location = value.as_ref().ok().copied();
        self.types.insert(address, value);
        if let Some(location) = location {
            let definition = self.base.definition();
            match &location.get(definition).body {
                blueprint_definition::TypeDeclarationKind::Struct { fields } => {
                    for (index, field) in fields.iter().enumerate() {
                        charge::<(TypeAddress, blueprint_definition::FieldId), usize>(
                            self.fields.len(),
                            reserve,
                        )?;
                        self.fields.entry((address, field.id)).or_insert(index);
                    }
                    self.source(SourceLocator::Fields(location), reserve)?;
                }
                blueprint_definition::TypeDeclarationKind::Enum { variants } => {
                    for (index, variant) in variants.iter().enumerate() {
                        charge::<(TypeAddress, blueprint_definition::VariantId), usize>(
                            self.variants.len(),
                            reserve,
                        )?;
                        self.variants.entry((address, variant.id)).or_insert(index);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub(super) fn build(&mut self, reserve: &mut Reserve<'_>) -> Result<(), ProjectCommandError> {
        let base = self.base.clone();
        let definition = base.definition();
        reserve(SignatureCacheCharge {
            source_visits: definition.imports.len() + definition.library_imports.len(),
            ..Default::default()
        })?;
        self.type_lookup_scan_items = definition.types.len()
            + definition.imports.len()
            + definition.library_imports.len()
            + 1;
        for import in &definition.library_imports {
            self.type_lookup_scan_items += import.library.types.len();
        }
        for import in &definition.imports {
            reserve(SignatureCacheCharge {
                source_visits: import.signature.required_import_types.len()
                    + import.signature.required_library_types.len(),
                ..Default::default()
            })?;
            self.type_lookup_scan_items += import.signature.required_types.len()
                + import.signature.required_import_types.len()
                + import.signature.required_library_types.len();
            self.type_lookup_stage_native = self.type_lookup_stage_native.max(
                (import.signature.required_import_types.len() + 1)
                    * size_of::<blueprint_definition::DeclarationSource>(),
            );
            for source in &import.signature.required_import_types {
                self.type_lookup_scan_items += source.types.len();
            }
            for source in &import.signature.required_library_types {
                self.type_lookup_scan_items += source.library.types.len();
            }
        }
        reserve(SignatureCacheCharge {
            source_visits: base.base.registry.definitions().len(),
            ..Default::default()
        })?;
        for declaration in 0..base.base.registry.definitions().len() {
            self.source(SourceLocator::Static { declaration }, reserve)?;
        }
        let mut node_graphs = BTreeMap::new();
        for (graph_index, graph) in definition.graphs.iter().enumerate() {
            reserve(SignatureCacheCharge {
                source_visits: graph.locals.len() + graph.data.nodes.len(),
                ..Default::default()
            })?;
            for (index, local) in graph.locals.iter().enumerate() {
                charge::<(GraphId, blueprint_definition::LocalVariableId), (usize, usize)>(
                    self.locals.len(),
                    reserve,
                )?;
                self.locals
                    .entry((graph.id, local.id))
                    .or_insert((graph_index, index));
            }
            for node in &graph.data.nodes {
                charge::<NodeId, GraphId>(node_graphs.len(), reserve)?;
                node_graphs.entry(node.id).or_insert(graph.id);
            }
        }
        for (index, variable) in definition.variables.iter().enumerate() {
            charge::<blueprint_definition::VariableId, usize>(self.variables.len(), reserve)?;
            self.variables.entry(variable.id).or_insert(index);
        }
        for (index, binding) in definition.bindings.iter().enumerate() {
            charge::<blueprint_definition::BindingId, usize>(self.bindings.len(), reserve)?;
            self.bindings.entry(binding.id).or_insert(index);
        }
        for (index, event) in definition.events.iter().enumerate() {
            charge::<blueprint_definition::EventId, usize>(self.events.len(), reserve)?;
            self.events.entry(event.id).or_insert(index);
            self.source(SourceLocator::Ports(PortLocator::Event(index)), reserve)?;
        }
        for (index, interface) in definition.interfaces.iter().enumerate() {
            charge::<blueprint_definition::ExportId, usize>(self.interfaces.len(), reserve)?;
            self.interfaces.entry(interface.id).or_insert(index);
            self.source(
                SourceLocator::Ports(PortLocator::Interface(index, false)),
                reserve,
            )?;
            self.source(
                SourceLocator::Ports(PortLocator::Interface(index, true)),
                reserve,
            )?;
        }
        for (index, import) in definition.imports.iter().enumerate() {
            charge::<blueprint_definition::ImportId, usize>(self.imports.len(), reserve)?;
            self.imports.entry(import.id).or_insert(index);
            self.source(
                SourceLocator::Ports(PortLocator::Public(index, false)),
                reserve,
            )?;
            self.source(
                SourceLocator::Ports(PortLocator::Public(index, true)),
                reserve,
            )?;
        }
        // 原 Parameter 查找顺序：handlers → event parameters → 同 graph interface inputs。
        let mut entry_events: BTreeMap<(GraphId, NodeId), BTreeSet<usize>> = BTreeMap::new();
        for handler in &definition.handlers {
            reserve(SignatureCacheCharge {
                source_visits: 1,
                ..Default::default()
            })?;
            if let Some(&event) = self.events.get(&handler.event) {
                charge::<(GraphId, NodeId), BTreeSet<usize>>(entry_events.len(), reserve)?;
                let entries = entry_events
                    .entry((handler.graph, handler.entry))
                    .or_default();
                charge::<usize, ()>(entries.len(), reserve)?;
                entries.insert(event);
                for (index, port) in definition.events[event].parameters.iter().enumerate() {
                    charge::<(GraphId, blueprint_definition::PortId), (PortLocator, usize)>(
                        self.parameters.len(),
                        reserve,
                    )?;
                    self.parameters
                        .entry((handler.graph, port.id))
                        .or_insert((PortLocator::Event(event), index));
                }
            }
        }
        for (event_index, event) in definition.events.iter().enumerate() {
            if let Some(entry) = event.entry {
                if let Some(graph) = node_graphs.get(&entry) {
                    charge::<(GraphId, NodeId), BTreeSet<usize>>(entry_events.len(), reserve)?;
                    let entries = entry_events.entry((*graph, entry)).or_default();
                    charge::<usize, ()>(entries.len(), reserve)?;
                    entries.insert(event_index);
                }
            }
        }
        for (key, events) in entry_events {
            let mut comparison = 0usize;
            for index in &events {
                comparison = comparison.saturating_add(definition.events[*index].parameters.len());
            }
            reserve(SignatureCacheCharge {
                source_visits: comparison,
                ..Default::default()
            })?;
            let mut text_visits = 0usize;
            let mut first_text = 0usize;
            for (ordinal, index) in events.iter().enumerate() {
                let bytes = definition.events[*index]
                    .parameters
                    .iter()
                    .map(|p| p.name.len())
                    .sum::<usize>();
                text_visits = text_visits.saturating_add(bytes);
                if ordinal == 0 {
                    first_text = bytes;
                }
            }
            text_visits = text_visits
                .saturating_add(first_text.saturating_mul(events.len().saturating_sub(1)));
            reserve(SignatureCacheCharge {
                text_visits,
                ..Default::default()
            })?;
            let proof = EntrySignatureContract::check(
                events
                    .iter()
                    .map(|index| definition.events[*index].parameters.as_slice()),
            );
            charge::<(GraphId, NodeId), EntryLocator>(self.entries.len(), reserve)?;
            self.entries.insert(
                key,
                EntryLocator {
                    first: events.first().copied(),
                    proof,
                },
            );
        }
        for (interface_index, interface) in definition.interfaces.iter().enumerate() {
            if let Some(graph) = interface.graph {
                for (index, port) in interface.inputs.iter().enumerate() {
                    charge::<(GraphId, blueprint_definition::PortId), (PortLocator, usize)>(
                        self.parameters.len(),
                        reserve,
                    )?;
                    self.parameters
                        .entry((graph, port.id))
                        .or_insert((PortLocator::Interface(interface_index, false), index));
                }
            }
        }
        for (import_index, import) in definition.library_imports.iter().enumerate() {
            charge::<
                blueprint_definition::LibraryImportId,
                BTreeMap<String, (usize, usize, Option<usize>)>,
            >(self.callables.len(), reserve)?;
            let mut functions = BTreeMap::new();
            let mut exact = BTreeMap::new();
            for (index, reference) in import.callables.iter().enumerate() {
                if let blueprint_definition::function_library::ImplementationRef::Wasm {
                    profile,
                    ..
                } = &reference.implementation
                {
                    self.max_callable_profile_bytes =
                        self.max_callable_profile_bytes.max(profile.len());
                }
                charge::<String, usize>(exact.len(), reserve)?;
                reserve(SignatureCacheCharge {
                    owned_text_bytes: reference.identity.function_id.len(),
                    ..Default::default()
                })?;
                exact
                    .entry(reference.identity.function_id.clone())
                    .or_insert(index);
            }
            for (index, function) in import.library.functions.iter().enumerate() {
                reserve(SignatureCacheCharge {
                    source_visits: 1,
                    ..Default::default()
                })?;
                charge::<String, (usize, usize, Option<usize>)>(functions.len(), reserve)?;
                reserve(SignatureCacheCharge {
                    owned_text_bytes: function.id.len(),
                    ..Default::default()
                })?;
                functions.entry(function.id.clone()).or_insert((
                    import_index,
                    index,
                    exact.get(function.id.as_str()).copied(),
                ));
                self.source(
                    SourceLocator::Callable {
                        import: import_index,
                        callable: index,
                        output: false,
                    },
                    reserve,
                )?;
                self.source(
                    SourceLocator::Callable {
                        import: import_index,
                        callable: index,
                        output: true,
                    },
                    reserve,
                )?;
                if let Some(&exact_index) = exact.get(function.id.as_str()) {
                    reserve(SignatureCacheCharge {
                        source_visits: 1,
                        work_units: node_budget::library_creation_measure_work(
                            function.id.len() + function.name.len(),
                        )?,
                        temporary_native: function.id.len() + function.name.len() + 256,
                        ..Default::default()
                    })?;
                    let property = blueprint_definition::LibraryCallProperty {
                        context_target: None,
                        import: Some(import.id),
                        function_id: function.id.clone(),
                        error_mode: LibraryErrorMode::Propagate,
                        input_overrides: BTreeMap::new(),
                        parameter_overrides: BTreeMap::new(),
                    };
                    let recipe = blueprint_definition::library_call_recipe(
                        import,
                        function,
                        &import.callables[exact_index],
                        &property,
                    )
                    .map_err(|e| super::invalid(e.to_string()))?;
                    let shape = self
                        .recipe_shape(&recipe)
                        .map_err(|e| super::invalid(e.to_string()))?;
                    let metrics = node_budget::LibraryCreationMetrics::from_source(
                        import.id, function, property, shape,
                    )?;
                    self.library_creation = Some(
                        self.library_creation
                            .map_or(metrics, |old| old.maximum(metrics)),
                    );
                }
            }
            self.max_callable_entries = self.max_callable_entries.max(functions.len());
            self.callables.entry(import.id).or_insert(functions);
            for (type_index, ty) in import.library.types.iter().enumerate() {
                self.add_type(
                    PinType::LibraryType {
                        import: import.id,
                        type_id: ty.id,
                    },
                    TypeLocator::Library(import_index, type_index),
                    reserve,
                )?;
            }
        }
        for (index, ty) in definition.types.iter().enumerate() {
            self.add_type(
                PinType::NamedType(ty.id),
                TypeLocator::Definition(index),
                reserve,
            )?;
        }
        for (import_index, import) in definition.imports.iter().enumerate() {
            for (index, ty) in import.signature.required_types.iter().enumerate() {
                self.add_type(
                    PinType::ImportedType {
                        import: import.id,
                        type_id: ty.id,
                    },
                    TypeLocator::Public(import_index, index),
                    reserve,
                )?;
            }
            for (contract_index, contract) in
                import.signature.required_import_types.iter().enumerate()
            {
                for (index, ty) in contract.types.iter().enumerate() {
                    self.add_type(
                        PinType::ImportedType {
                            import: import.id,
                            type_id: ty.id,
                        },
                        TypeLocator::Forwarded(import_index, contract_index, index),
                        reserve,
                    )?;
                }
            }
            for (library_index, library) in
                import.signature.required_library_types.iter().enumerate()
            {
                for (index, ty) in library.library.types.iter().enumerate() {
                    self.add_type(
                        PinType::ImportedLibraryType {
                            import: import.id,
                            library: library.id,
                            type_id: ty.id,
                        },
                        TypeLocator::PublicLibrary(import_index, library_index, index),
                        reserve,
                    )?;
                }
            }
        }
        for (index, signature) in self.hosts.signatures.iter().enumerate() {
            for output in [false, true] {
                let values = if output {
                    &signature.outputs
                } else {
                    &signature.inputs
                };
                let key = SignatureSlice::Pins(values).key();
                if !self.sources.contains_key(&key) {
                    charge::<SignatureSliceKey, SignatureSliceMeasure>(
                        self.sources.len(),
                        reserve,
                    )?;
                    reserve(SignatureCacheCharge {
                        source_visits: values.len(),
                        owner_native: size_of::<HostSourceOwner>() + 2 * size_of::<usize>(),
                        ..Default::default()
                    })?;
                    self.sources.insert(
                        key,
                        SignatureSliceMeasure::from_owner(Arc::new(HostSourceOwner {
                            hosts: self.hosts.clone(),
                            index,
                            output,
                        }))
                        .map_err(|e| super::invalid(e.to_string()))?,
                    );
                    self.source_owner_native +=
                        size_of::<HostSourceOwner>() + 2 * size_of::<usize>();
                }
            }
        }
        Ok(())
    }
    /// 供原 retained/layout 算法消费真实容器；共享 Base/catalog 数据另由唯一 owner 计一次。
    pub(in super::super) fn visit_layouts(&self, mut visit: impl FnMut(usize, usize)) {
        macro_rules! map {
            ($name:ident,$key:ty,$value:ty) => {
                visit(self.$name.len(), size_of::<($key, $value)>())
            };
        }
        map!(interfaces, blueprint_definition::ExportId, usize);
        map!(
            locals,
            (GraphId, blueprint_definition::LocalVariableId),
            (usize, usize)
        );
        map!(variables, blueprint_definition::VariableId, usize);
        map!(bindings, blueprint_definition::BindingId, usize);
        map!(events, blueprint_definition::EventId, usize);
        map!(imports, blueprint_definition::ImportId, usize);
        map!(
            parameters,
            (GraphId, blueprint_definition::PortId),
            (PortLocator, usize)
        );
        map!(entries, (GraphId, NodeId), EntryLocator);
        map!(types,TypeAddress,Result<TypeLocator,DefinitionError>);
        map!(fields, (TypeAddress, blueprint_definition::FieldId), usize);
        map!(
            variants,
            (TypeAddress, blueprint_definition::VariantId),
            usize
        );
        map!(callables,blueprint_definition::LibraryImportId,BTreeMap<String,(usize,usize,Option<usize>)>);
        map!(sources, SignatureSliceKey, SignatureSliceMeasure);
        for values in self.callables.values() {
            visit(
                values.len(),
                size_of::<(String, (usize, usize, Option<usize>))>(),
            );
        }
        visit(
            self.hosts.operations.len(),
            size_of::<((blueprint_definition::HostOperation, u32), usize)>(),
        );
    }
    pub(in super::super) fn retained_owned_text_bytes(&self) -> usize {
        self.hosts.catalog_namespace.capacity()
            + self
                .callables
                .values()
                .flat_map(|m| m.keys())
                .map(String::capacity)
                .sum::<usize>()
            + self
                .types
                .values()
                .filter_map(|v| v.as_ref().err())
                .map(|e| match e {
                    DefinitionError::InvalidDeclaration(message) => message.capacity(),
                    _ => 0,
                })
                .sum::<usize>()
    }
    pub(in super::super) fn selection_upper(&self) -> (u64, u64) {
        (self.selection_native, self.selection_work)
    }
    pub(in super::super) fn source_owner_native(&self) -> usize {
        self.source_owner_native
    }
}
