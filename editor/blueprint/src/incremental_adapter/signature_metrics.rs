//! 已预付的签名来源索引。只持实际 immutable owner lease、locator 和数字统计。
//! Working 持此缓存；Base 不持它，因而 source proof 持 Arc<Base> 不形成反向环。
use super::*;
use blueprint_definition::{
    EntrySignatureContract, HostSignature, HostSignatureRef, HostSignatureSource, SignatureLookup,
    SignatureNodeView, SignatureRecipe, SignatureShape, SignatureSlice, SignatureSliceKey,
    SignatureSliceMeasure, SignatureSliceOwner,
};
use std::mem::size_of;

/// 结构费用输入交给原 preparation sink；不在此建立另一套预算或额度。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SignatureCacheCharge {
    pub work_units: u64,
    pub map_len_after: usize,
    pub map_entry_native: usize,
    pub owned_text_bytes: usize,
    pub source_visits: usize,
    pub text_visits: usize,
    pub temporary_native: usize,
    pub owner_native: usize,
}
type Reserve<'a> = dyn FnMut(SignatureCacheCharge) -> Result<(), ProjectCommandError> + 'a;
fn charge<K, V>(len: usize, reserve: &mut Reserve<'_>) -> Result<(), ProjectCommandError> {
    reserve(SignatureCacheCharge {
        map_len_after: len.saturating_add(1),
        map_entry_native: size_of::<(K, V)>(),
        ..Default::default()
    })
}
fn invalid_source(message: &str) -> DefinitionError {
    DefinitionError::InvalidDeclaration(message.into())
}

/// Exact owner of a signature source. An import edit rebuilds only the
/// compiler's type/import publication metadata; graph bodies stay in Working.
#[derive(Clone)]
pub(super) struct SignatureSource {
    base: Arc<Base>,
    projection: Option<Arc<BlueprintDefinition>>,
}
impl SignatureSource {
    pub(super) fn baseline(base: Arc<Base>) -> Self {
        Self {
            base,
            projection: None,
        }
    }
    pub(super) fn published(base: Arc<Base>, projection: Arc<BlueprintDefinition>) -> Self {
        Self {
            base,
            projection: Some(projection),
        }
    }
    pub(super) fn definition(&self) -> &BlueprintDefinition {
        self.projection
            .as_deref()
            .unwrap_or_else(|| self.base.document.definition())
    }
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.base, &other.base)
            && match (&self.projection, &other.projection) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
/// 保留实际目录与其完整配置身份，以及已验证的 Definition→Host PinType 解析结果。
/// constructor 仅用于原 compiler 已预付 exact-source 验证之后的内部交接。
pub(super) struct ResolvedHostSignatures {
    base: SignatureSource,
    pub(super) catalog_namespace: String,
    pub(super) catalog_generation: u64,
    pub(super) catalog_schema: u32,
    pub(super) catalog_rules: u32,
    pub(super) catalog: Arc<[blueprint::HostOperationSpec]>,
    signatures: Vec<HostSignature>,
    operations: BTreeMap<(blueprint_definition::HostOperation, u32), usize>,
}
impl ResolvedHostSignatures {
    pub(super) fn from_prepared_catalog(
        base: Arc<Base>,
        identity: blueprint::host_catalog::HostCatalogIdentity<'_>,
        catalog: Arc<[blueprint::HostOperationSpec]>,
        signatures: Vec<HostSignature>,
        reserve: &mut Reserve<'_>,
    ) -> Result<Arc<Self>, ProjectCommandError> {
        Self::from_source(
            SignatureSource::baseline(base),
            identity,
            catalog,
            signatures,
            reserve,
        )
    }
    pub(super) fn from_source(
        base: SignatureSource,
        identity: blueprint::host_catalog::HostCatalogIdentity<'_>,
        catalog: Arc<[blueprint::HostOperationSpec]>,
        signatures: Vec<HostSignature>,
        reserve: &mut Reserve<'_>,
    ) -> Result<Arc<Self>, ProjectCommandError> {
        reserve(SignatureCacheCharge {
            owned_text_bytes: identity.namespace.len(),
            owner_native: size_of::<Self>() + 2 * size_of::<usize>(),
            ..Default::default()
        })?;
        let mut operations = BTreeMap::new();
        for (index, signature) in signatures.iter().enumerate() {
            charge::<(blueprint_definition::HostOperation, u32), usize>(operations.len(), reserve)?;
            operations
                .entry((signature.operation, signature.version))
                .or_insert(index);
        }
        Ok(Arc::new(Self {
            base,
            catalog_namespace: identity.namespace.to_owned(),
            catalog_generation: identity.generation,
            catalog_schema: identity.schema,
            catalog_rules: identity.rules,
            catalog,
            signatures,
            operations,
        }))
    }
    pub(super) fn matches_catalog(
        &self,
        identity: blueprint::host_catalog::HostCatalogIdentity<'_>,
    ) -> bool {
        self.catalog_namespace == identity.namespace
            && self.catalog_generation == identity.generation
            && self.catalog_schema == identity.schema
            && self.catalog_rules == identity.rules
    }
    pub(super) fn signatures(&self) -> &[HostSignature] {
        &self.signatures
    }
}
impl HostSignatureSource for ResolvedHostSignatures {
    fn signature(
        &self,
        operation: blueprint_definition::HostOperation,
        version: u32,
    ) -> Option<HostSignatureRef<'_>> {
        let signature = &self.signatures[*self.operations.get(&(operation, version))?];
        Some(HostSignatureRef {
            operation,
            version,
            inputs: &signature.inputs,
            outputs: &signature.outputs,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TypeAddress {
    Definition(blueprint_definition::TypeId),
    Imported(blueprint_definition::ImportId, blueprint_definition::TypeId),
    Library(
        blueprint_definition::LibraryImportId,
        blueprint_definition::TypeId,
    ),
    ImportedLibrary(
        blueprint_definition::ImportId,
        blueprint_definition::LibraryImportId,
        blueprint_definition::TypeId,
    ),
}
impl TypeAddress {
    fn of(ty: PinType) -> Option<Self> {
        match ty {
            PinType::NamedType(id) => Some(Self::Definition(id)),
            PinType::ImportedType { import, type_id } => Some(Self::Imported(import, type_id)),
            PinType::LibraryType { import, type_id } => Some(Self::Library(import, type_id)),
            PinType::ImportedLibraryType {
                import,
                library,
                type_id,
            } => Some(Self::ImportedLibrary(import, library, type_id)),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum TypeLocator {
    Definition(usize),
    Public(usize, usize),
    Forwarded(usize, usize, usize),
    Library(usize, usize),
    PublicLibrary(usize, usize, usize),
}
impl TypeLocator {
    fn get(self, definition: &BlueprintDefinition) -> &blueprint_definition::TypeDeclaration {
        match self {
            Self::Definition(i) => &definition.types[i],
            Self::Public(i, t) => &definition.imports[i].signature.required_types[t],
            Self::Forwarded(i, c, t) => {
                &definition.imports[i].signature.required_import_types[c].types[t]
            }
            Self::Library(i, t) => &definition.library_imports[i].library.types[t],
            Self::PublicLibrary(i, l, t) => {
                &definition.imports[i].signature.required_library_types[l]
                    .library
                    .types[t]
            }
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum PortLocator {
    Event(usize),
    Interface(usize, bool),
    Public(usize, bool),
}
impl PortLocator {
    fn get(self, definition: &BlueprintDefinition) -> &[blueprint_definition::PortDeclaration] {
        match self {
            Self::Event(i) => &definition.events[i].parameters,
            Self::Interface(i, false) => &definition.interfaces[i].inputs,
            Self::Interface(i, true) => &definition.interfaces[i].outputs,
            Self::Public(i, false) => &definition.imports[i].signature.inputs,
            Self::Public(i, true) => &definition.imports[i].signature.outputs,
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum SourceLocator {
    Ports(PortLocator),
    Callable {
        import: usize,
        callable: usize,
        output: bool,
    },
    Fields(TypeLocator),
    Static {
        declaration: usize,
    },
}
struct DefinitionSourceOwner {
    base: SignatureSource,
    source: SourceLocator,
}
impl SignatureSliceOwner for DefinitionSourceOwner {
    fn source(&self) -> SignatureSlice<'_> {
        let definition = self.base.definition();
        match self.source {
            SourceLocator::Ports(location) => SignatureSlice::Ports(location.get(definition)),
            SourceLocator::Callable {
                import,
                callable,
                output,
            } => {
                let callable = &definition.library_imports[import].library.functions[callable];
                SignatureSlice::Callable(if output {
                    &callable.outputs
                } else {
                    &callable.inputs
                })
            }
            SourceLocator::Fields(location) => {
                let blueprint_definition::TypeDeclarationKind::Struct { fields } =
                    &location.get(definition).body
                else {
                    unreachable!("validated struct locator")
                };
                SignatureSlice::Fields(fields)
            }
            SourceLocator::Static { declaration } => SignatureSlice::Pins(
                self.base.base.registry.definitions()[declaration]
                    .template
                    .pins(),
            ),
        }
    }
}
struct HostSourceOwner {
    hosts: Arc<ResolvedHostSignatures>,
    index: usize,
    output: bool,
}
impl SignatureSliceOwner for HostSourceOwner {
    fn source(&self) -> SignatureSlice<'_> {
        let signature = &self.hosts.signatures[self.index];
        SignatureSlice::Pins(if self.output {
            &signature.outputs
        } else {
            &signature.inputs
        })
    }
}
#[derive(Clone, Copy)]
struct EntryLocator {
    first: Option<usize>,
    proof: EntrySignatureContract,
}

/// Target-only current entry membership, borrowing the unchanged parameter
/// contracts from their existing immutable event source. This is a temporary
/// lookup view, not another signature cache or declaration authority.
pub(super) struct CurrentEntryLookup<'a> {
    inline: Option<&'a Working>,
    cache: &'a SignatureMetrics,
    graph: GraphId,
    node: Option<NodeId>,
    first: Option<&'a [blueprint_definition::PortDeclaration]>,
    proof: EntrySignatureContract,
    current_membership: bool,
}

pub(super) struct SignatureMetrics {
    base: SignatureSource,
    hosts: Arc<ResolvedHostSignatures>,
    interfaces: BTreeMap<blueprint_definition::ExportId, usize>,
    locals: BTreeMap<(GraphId, blueprint_definition::LocalVariableId), (usize, usize)>,
    variables: BTreeMap<blueprint_definition::VariableId, usize>,
    bindings: BTreeMap<blueprint_definition::BindingId, usize>,
    events: BTreeMap<blueprint_definition::EventId, usize>,
    imports: BTreeMap<blueprint_definition::ImportId, usize>,
    parameters: BTreeMap<(GraphId, blueprint_definition::PortId), (PortLocator, usize)>,
    entries: BTreeMap<(GraphId, NodeId), EntryLocator>,
    types: BTreeMap<TypeAddress, Result<TypeLocator, DefinitionError>>,
    fields: BTreeMap<(TypeAddress, blueprint_definition::FieldId), usize>,
    variants: BTreeMap<(TypeAddress, blueprint_definition::VariantId), usize>,
    callables: BTreeMap<
        blueprint_definition::LibraryImportId,
        BTreeMap<String, (usize, usize, Option<usize>)>,
    >,
    sources: BTreeMap<SignatureSliceKey, SignatureSliceMeasure>,
    source_owner_native: usize,
    selection_native: u64,
    selection_work: u64,
    type_lookup_scan_items: usize,
    type_lookup_stage_native: usize,
    max_callable_entries: usize,
    max_callable_profile_bytes: usize,
    sort_metadata_nodes: u64,
    library_creation: Option<node_budget::LibraryCreationMetrics>,
    library_source_native: u64,
}
impl<'a> CurrentEntryLookup<'a> {
    pub(super) fn prospective(w: &'a Working, graph: GraphId) -> Result<Self, ProjectCommandError> {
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
    pub(super) fn from_inline(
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
    pub(super) fn with_current_source_visit<'a>(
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
    /// declaration order, after paying their locator and parameter-comparison
    /// visits. Event declarations and parameters are not edited by NodeDelete;
    /// selecting their original immutable slices preserves the measured-source
    /// proof even after cold canonical load has lost the old entry mapping.
    pub(super) fn with_current_entry_events(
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
    /// A parameter node selects only its exact PortId from the affected current
    /// event sources. Unrelated parameters in different handlers may differ;
    /// only duplicate matches for this actual symbol must agree exactly.
    pub(super) fn with_current_parameter_events(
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
    /// 每次结构访问/索引 append/owner 分配均先调用原 preparation reserve。
    /// full open 与来源替换重建；公共字段更新保留同一 Base，不能重新扫描来源。
    pub(super) fn cold_from_base(
        base: Arc<Base>,
        hosts: Arc<ResolvedHostSignatures>,
        reserve: &mut Reserve<'_>,
    ) -> Result<Arc<Self>, ProjectCommandError> {
        Self::cold_from_source(SignatureSource::baseline(base), hosts, reserve)
    }
    pub(super) fn cold_from_source(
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
            sort_metadata_nodes: 0,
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
        let mut metadata = 3usize
            + definition.graphs.len()
            + definition.variables.len()
            + definition.events.len()
            + definition.interfaces.len()
            + definition.library_imports.len()
            + definition.imports.len()
            + definition.bindings.len()
            + definition.handlers.len()
            + definition.types.len();
        for graph in &definition.graphs {
            metadata = metadata
                .checked_add(graph.locals.len())
                .ok_or_else(|| super::invalid("sort metadata count overflow"))?;
        }
        for event in &definition.events {
            metadata = metadata
                .checked_add(event.parameters.len())
                .ok_or_else(|| super::invalid("sort metadata count overflow"))?;
        }
        for interface in &definition.interfaces {
            metadata = metadata
                .checked_add(interface.inputs.len() + interface.outputs.len())
                .ok_or_else(|| super::invalid("sort metadata count overflow"))?;
        }
        for ty in &definition.types {
            metadata = metadata
                .checked_add(match &ty.body {
                    blueprint_definition::TypeDeclarationKind::Struct { fields } => fields.len(),
                    blueprint_definition::TypeDeclarationKind::Enum { variants } => variants.len(),
                    _ => 0,
                })
                .ok_or_else(|| super::invalid("sort metadata count overflow"))?;
        }
        result.sort_metadata_nodes = metadata as u64;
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
    pub(super) fn library_creation_profile(&self) -> Option<&node_budget::LibraryCreationMetrics> {
        self.library_creation.as_ref()
    }
    pub(super) fn library_creation_source_native(&self) -> u64 {
        self.library_source_native
    }
    pub(super) fn library_lookup_upper(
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
    pub(super) fn row_lookup(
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
    pub(super) fn sort_metadata_nodes(&self) -> u64 {
        self.sort_metadata_nodes
    }
    pub(super) fn host_lease(&self) -> &Arc<ResolvedHostSignatures> {
        &self.hosts
    }
    pub(super) fn retained_inline_native(&self) -> usize {
        size_of::<Self>() + size_of::<ResolvedHostSignatures>() + 4 * size_of::<usize>()
    }
    pub(super) fn matches_base(&self, base: &Arc<Base>) -> bool {
        Arc::ptr_eq(&self.base.base, base)
    }
    pub(super) fn recipe<'a>(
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
    pub(super) fn static_shape(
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
    pub(super) fn library_shape_key(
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
    pub(super) fn mode_shape(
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
    pub(super) fn shape(
        &self,
        graph: GraphId,
        node: SignatureNodeView<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        self.recipe_shape(&self.recipe(graph, node)?)
    }
    pub(super) fn recipe_shape(
        &self,
        recipe: &SignatureRecipe<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        recipe.shape_upper(&|source: SignatureSlice<'_>| self.measured_slice(source))
    }
    fn measured_slice(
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
    fn source(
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
    fn add_type(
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
    fn build(&mut self, reserve: &mut Reserve<'_>) -> Result<(), ProjectCommandError> {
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
    pub(super) fn visit_layouts(&self, mut visit: impl FnMut(usize, usize)) {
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
    pub(super) fn retained_owned_text_bytes(&self) -> usize {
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
    pub(super) fn selection_upper(&self) -> (u64, u64) {
        (self.selection_native, self.selection_work)
    }
    pub(super) fn source_owner_native(&self) -> usize {
        self.source_owner_native
    }
}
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
    pub(super) fn matches_base(&self, base: &Arc<Base>) -> bool {
        self.cache.matches_base(base)
    }
    pub(super) fn belongs_to(&self, graph: GraphId, node: NodeId) -> bool {
        self.graph == graph && self.node == Some(node)
    }
    pub(super) fn recipe<'a>(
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
    pub(super) fn shape(
        &self,
        graph: GraphId,
        node: SignatureNodeView<'_>,
    ) -> Result<SignatureShape, DefinitionError> {
        let recipe = self.recipe(graph, node)?;
        self.measured_recipe(&recipe)
    }
    pub(super) fn measured_recipe(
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
    pub(super) fn validate_node_signature(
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
    pub(super) fn row_lookup(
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

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_definition::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn base(definition: BlueprintDefinition) -> Arc<Base> {
        let mut ids = SequenceIdGenerator::new(95_200_000);
        Arc::new(Base {
            asset: ids.generate(),
            document: Document::Definition(definition),
            original: super::super::OriginalBytes::Owned(Vec::new()),
            locations: BTreeMap::new(),
            initial_nodes: NodeTables::default(),
            initial_wires: None,
            required_enabled: BTreeSet::new(),
            references: Vec::new(),
            registry: Arc::new(BlueprintNodeRegistry::new()),
            environment: None,
            retained_native: 0,
            author_document_native: 0,
            create_profiles: node_budget::CreateProfiles::default(),
        })
    }
    fn fixture() -> (Arc<Base>, GraphId, NodeData) {
        let mut ids = SequenceIdGenerator::new(95_100_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "Main".into(),
            locals: Vec::new(),
            data: GraphData::default(),
        });
        definition.graphs[0].data.push_node(node.clone(), [0., 0.]);
        (base(definition), graph, node)
    }
    fn build_cache(base: Arc<Base>) -> Arc<SignatureMetrics> {
        let hosts = ResolvedHostSignatures::from_prepared_catalog(
            base.clone(),
            blueprint::host_catalog::HostCatalogIdentity {
                namespace: "org.qa.signature-cache",
                generation: 8,
                schema: 1,
                rules: 1,
            },
            Arc::from(Vec::<blueprint::HostOperationSpec>::new()),
            Vec::new(),
            &mut |_| Ok(()),
        )
        .unwrap();
        SignatureMetrics::cold_from_base(base, hosts, &mut |_| Ok(())).unwrap()
    }
    fn assert_shape(cache: &SignatureMetrics, graph: GraphId, node: &NodeData) {
        let recipe = cache.recipe(graph, node.into()).unwrap();
        let pins = recipe.emit().unwrap();
        let shape = cache.shape(graph, node.into()).unwrap();
        assert_eq!(shape.pins, pins.len() as u64);
        assert_eq!(
            shape.id_bytes,
            pins.iter().map(|p| p.id.len() as u64).sum::<u64>()
        );
        assert_eq!(
            shape.label_bytes,
            pins.iter().map(|p| p.label.len() as u64).sum::<u64>()
        );
        assert_eq!(
            pins,
            blueprint_definition::node_pin_layout_recipe(
                cache.base.definition(),
                graph,
                node.into(),
                cache.hosts.as_ref()
            )
            .unwrap()
            .emit()
            .unwrap()
        );
    }
    #[test]
    fn measured_ranges_cover_all_request_counts_without_business_budget_table() {
        let (base, graph, mut node) = fixture();
        let cache = build_cache(base);
        for count in 1..=8 {
            node.format_text_arguments = count;
            assert_shape(&cache, graph, &node);
        }
    }
    #[test]
    fn cache_keeps_source_alive_without_a_base_cycle_and_rejects_other_host_root() {
        let (base, _, _) = fixture();
        let weak = Arc::downgrade(&base);
        let cache = build_cache(base.clone());
        drop(base);
        assert!(weak.upgrade().is_some());
        let (other, _, _) = fixture();
        assert!(!cache.matches_base(&other));
        assert!(
            SignatureMetrics::cold_from_base(other, cache.hosts.clone(), &mut |_| Ok(())).is_err()
        );
        drop(cache);
        assert!(weak.upgrade().is_none());
    }
    #[test]
    fn failed_existing_preparation_reservation_stops_before_building_a_cache() {
        let (base, _, _) = fixture();
        let hosts = ResolvedHostSignatures::from_prepared_catalog(
            base.clone(),
            blueprint::host_catalog::HostCatalogIdentity {
                namespace: "org.qa.signature-cache",
                generation: 9,
                schema: 1,
                rules: 1,
            },
            Arc::from(Vec::<blueprint::HostOperationSpec>::new()),
            Vec::new(),
            &mut |_| Ok(()),
        )
        .unwrap();
        let mut calls = 0;
        let error = SignatureMetrics::cold_from_base(base, hosts, &mut |_| {
            calls += 1;
            Err(super::super::invalid(
                "original preparation budget rejected",
            ))
        });
        assert!(error.is_err());
        assert_eq!(calls, 1);
    }
    #[test]
    fn entry_compatibility_and_first_parameter_order_come_from_actual_declarations() {
        let (old, graph, _) = fixture();
        let mut definition = old.document.definition().clone();
        let mut ids = SequenceIdGenerator::new(95_300_000);
        let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
        let event = ids.generate();
        let port = ids.generate();
        definition.graphs[0]
            .data
            .push_node(begin.clone(), [300., 0.]);
        definition.events.push(EventDeclaration {
            host_event: None,
            entry: Some(begin.id),
            id: event,
            name: "Begin".into(),
            parameters: vec![PortDeclaration {
                id: port,
                name: "value".into(),
                data_type: PinType::Number,
            }],
        });
        let mut parameter = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
        parameter.property = NodeProperty::Parameter(Some(port));
        definition.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry: begin.id,
            target: None,
            host_event: "test.begin".into(),
        });
        let cache = build_cache(base(definition.clone()));
        assert_shape(&cache, graph, &begin);
        assert_shape(&cache, graph, &parameter);
        let mut incompatible = definition.events[0].clone();
        incompatible.id = ids.generate();
        incompatible.parameters[0].name = "different contract".into();
        definition.events.push(incompatible);
        let cache = build_cache(base(definition));
        assert!(cache.recipe(graph, (&begin).into()).is_err());
    }
    #[test]
    fn current_entry_lookup_restores_cold_deleted_parameter_source_without_rebuilding_cache() {
        let (old, graph, _) = fixture();
        let mut definition = old.document.definition().clone();
        let mut ids = SequenceIdGenerator::new(95_310_000);
        let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
        let event = ids.generate();
        let port = ids.generate();
        // This is the canonical after-delete shape: declaration retained, both
        // old entry and handler removed. The cold cache must not invent membership.
        definition.events.push(EventDeclaration {
            host_event: Some("test.parameterized".into()),
            entry: None,
            id: event,
            name: "Parameterized".into(),
            parameters: vec![PortDeclaration {
                id: port,
                name: "value".into(),
                data_type: PinType::Number,
            }],
        });
        let cache = build_cache(base(definition));
        assert!(cache.entry_parameters(graph, begin.id).unwrap().is_none());
        let lookup = cache
            .with_current_entry_events(graph, begin.id, [event].into_iter())
            .unwrap();
        let pins = lookup
            .recipe(graph, (&begin).into())
            .unwrap()
            .emit()
            .unwrap();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[1].port, Some(port));
        assert_eq!(pins[1].data_type, PinType::Number);
        assert!(lookup.validate_node_signature(graph, &begin).is_err());
        let mut restored = begin.clone();
        restored.dynamic_pins = pins.clone();
        restored.pins.push(ids.generate());
        assert!(lookup.validate_node_signature(graph, &restored).is_ok());
        assert_eq!(lookup.shape(graph, (&begin).into()).unwrap().pins, 2);
        assert!(std::ptr::eq(
            lookup
                .entry_parameters(graph, begin.id)
                .unwrap()
                .unwrap()
                .as_ptr(),
            cache.event(event).unwrap().parameters.as_ptr(),
        ));
        assert!(
            cache.entry_parameters(graph, begin.id).unwrap().is_none(),
            "the temporary lookup must not mutate the cold cache"
        );
        let other = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
        assert!(lookup.recipe(graph, (&other).into()).is_err());
    }
    #[test]
    fn current_entry_lookup_rejects_missing_and_incompatible_current_event_contracts() {
        let (old, graph, _) = fixture();
        let mut definition = old.document.definition().clone();
        let mut ids = SequenceIdGenerator::new(95_320_000);
        let node = ids.generate();
        let first = ids.generate();
        let second = ids.generate();
        let port = ids.generate();
        for (id, ty) in [(first, PinType::Number), (second, PinType::String)] {
            definition.events.push(EventDeclaration {
                host_event: None,
                entry: None,
                id,
                name: id.to_string(),
                parameters: vec![PortDeclaration {
                    id: port,
                    name: "value".into(),
                    data_type: ty,
                }],
            });
        }
        let cache = build_cache(base(definition));
        assert!(
            cache
                .with_current_entry_events(graph, node, [ids.generate()].into_iter())
                .is_err()
        );
        assert!(
            cache
                .with_current_entry_events(graph, node, [first, second].into_iter())
                .is_err()
        );
    }
    #[test]
    fn current_parameter_lookup_compares_only_the_selected_symbol_across_affected_events() {
        let (old, graph, _) = fixture();
        let mut definition = old.document.definition().clone();
        let mut ids = SequenceIdGenerator::new(95_330_000);
        let mut parameter_node = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
        let selected = ids.generate();
        parameter_node.property = NodeProperty::Parameter(Some(selected));
        let first = ids.generate();
        let second = ids.generate();
        let conflicting = ids.generate();
        for (id, ty, extra) in [
            (first, PinType::Number, false),
            (second, PinType::Number, true),
            (conflicting, PinType::String, false),
        ] {
            let mut parameters = vec![PortDeclaration {
                id: selected,
                name: "value".into(),
                data_type: ty,
            }];
            if extra {
                parameters.push(PortDeclaration {
                    id: ids.generate(),
                    name: "unrelated".into(),
                    data_type: PinType::Boolean,
                });
            }
            definition.events.push(EventDeclaration {
                host_event: None,
                entry: None,
                id,
                name: id.to_string(),
                parameters,
            });
        }
        let cache = build_cache(base(definition));
        assert!(cache.parameter(graph, selected).is_none());
        assert!(
            cache
                .with_current_entry_events(graph, parameter_node.id, [first, second].into_iter())
                .is_err()
        );
        let lookup = cache
            .with_current_parameter_events(
                graph,
                parameter_node.id,
                selected,
                [first, second].into_iter(),
            )
            .unwrap();
        let pins = lookup
            .recipe(graph, (&parameter_node).into())
            .unwrap()
            .emit()
            .unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].port, Some(selected));
        assert_eq!(pins[0].data_type, PinType::Number);
        assert!(
            cache
                .with_current_parameter_events(
                    graph,
                    parameter_node.id,
                    selected,
                    [first, conflicting].into_iter(),
                )
                .is_err()
        );
    }
    #[test]
    fn callable_and_struct_sources_use_resolved_declarations_with_exact_pin_order() {
        use blueprint_definition::function_library::*;
        let (old, graph, _) = fixture();
        let mut definition = old.document.definition().clone();
        let mut ids = SequenceIdGenerator::new(95_400_000);
        let library: LibrarySpec = serde_json::from_str(include_str!(
            "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        let import = ids.generate();
        let function_id = library.functions[0].id.clone();
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: function_id.clone(),
                contract_version: library.functions[0].version.clone(),
                contract_digest: format!("sha256:{}", "b".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "source-cache-test".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        definition.library_imports.push(LibraryImport {
            reference_owner: None,
            id: import,
            library,
            callables: vec![reference],
            package_source: None,
        });
        let mut callable = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
        callable.property = NodeProperty::LibraryCall(LibraryCallProperty {
            import: Some(import),
            function_id,
            ..Default::default()
        });
        let ty = ids.generate();
        definition.types.push(TypeDeclaration {
            id: ty,
            name: "Pair".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        id: ids.generate(),
                        name: "First".into(),
                        data_type: PinType::Number,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: ids.generate(),
                        name: "Second".into(),
                        data_type: PinType::Integer,
                        numeric: None,
                    },
                ],
            },
        });
        let mut structure = NodeData::new(ids.generate(), NodeTemplate::StructMake);
        structure.property = NodeProperty::Collection(CollectionProperty {
            ty: Some(PinType::NamedType(ty)),
            field: None,
            variant: None,
            body: None,
            count: 0,
        });
        let cache = build_cache(base(definition));
        assert_shape(&cache, graph, &callable);
        assert_shape(&cache, graph, &structure);
    }
    #[test]
    fn changed_actual_host_catalog_uses_cached_exact_signature_data() {
        let (base, graph, _) = fixture();
        let operation = blueprint_definition::HostOperation::UiGetText;
        let mut ids = SequenceIdGenerator::new(95_500_000);
        let mut node = NodeData::new(ids.generate(), NodeTemplate::HostQuery);
        node.property = NodeProperty::HostCall(HostCallProperty {
            operation: Some(operation),
            version: 19,
        });
        for outputs in [1, 5] {
            let specs: Arc<[blueprint::HostOperationSpec]> =
                Arc::from(vec![blueprint::HostOperationSpec {
                    operation,
                    version: 19,
                    kind: operation.kind(),
                    inputs: vec![blueprint::HostParameter {
                        name: "custom_receiver".into(),
                        ty: blueprint::ValueType::Handle,
                        object_kind: None,
                    }],
                    outputs: (0..outputs)
                        .map(|i| blueprint::HostParameter {
                            name: format!("custom_output_{i}"),
                            ty: blueprint::ValueType::Float,
                            object_kind: None,
                        })
                        .collect(),
                }]);
            let signatures = crate::program_compiler::host_signatures_for_definition(
                base.document.definition(),
                &specs,
            )
            .unwrap();
            let hosts = ResolvedHostSignatures::from_prepared_catalog(
                base.clone(),
                blueprint::host_catalog::HostCatalogIdentity {
                    namespace: "org.qa.variable-host-catalog",
                    generation: outputs,
                    schema: 1,
                    rules: 2,
                },
                specs,
                signatures,
                &mut |_| Ok(()),
            )
            .unwrap();
            let cache =
                SignatureMetrics::cold_from_base(base.clone(), hosts, &mut |_| Ok(())).unwrap();
            assert_shape(&cache, graph, &node);
            assert_eq!(
                cache.shape(graph, (&node).into()).unwrap().pins,
                1 + outputs
            );
        }
    }
}

fn selection_source_upper(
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
    fn ty(value: &TypeDeclaration, prefix: usize, add: &mut impl FnMut(usize)) {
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
pub(super) fn choice_native_unit() -> u64 {
    let tree = (11
        * (size_of::<cell_semantics::SemanticName>() + size_of::<cell_semantics::SemanticValue>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    tree * 3 + 8 * size_of::<cell_semantics::SemanticValue>() as u64 + 4096
}
