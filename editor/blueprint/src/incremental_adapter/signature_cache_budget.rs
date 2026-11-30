//! 签名缓存的原 opening 子项上界。raw/decoded 使用相同语义计数，不读取 raw 字节长度作施工信用。
//! 本模块不创建预算池；主 writer 在原 opening 预付后以同一 upper enforcement 逐 append 消费。
use super::*;
use blueprint_definition::{SignatureShape, SignatureSliceKey, SignatureSliceMeasure};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::{fmt, mem::size_of};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct DecodedSignatureCounts {
    graphs: u64,
    nodes: u64,
    locals: u64,
    variables: u64,
    bindings: u64,
    events: u64,
    interfaces: u64,
    handlers: u64,
    imports: u64,
    types: u64,
    type_contracts: u64,
    fields: u64,
    variants: u64,
    libraries: u64,
    functions: u64,
    ports: u64,
    callable_ports: u64,
    exact_refs: u64,
    semantic_text: u64,
    max_text: u64,
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("signature cache count overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("signature cache count overflow"))
}
fn sum(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0, |a, b| add(a, *b))
}
impl DecodedSignatureCounts {
    pub(super) fn current_opening_rows(self, source_nodes: u64) -> current_members::OpeningRows {
        current_members::OpeningRows {
            graphs: self.graphs,
            nodes: self.nodes.max(source_nodes),
            variables: self.variables,
            interfaces: self.interfaces,
            events: self.events,
            handlers: self.handlers,
            // This count includes every Event parameter as well as unrelated
            // Interface/Import ports. The cold index uses only the former.
            parameters: self.ports,
        }
    }

    pub(super) fn header_row_count(&self) -> Result<u64, ProjectCommandError> {
        sum(&[
            1,
            self.graphs,
            self.variables,
            self.locals,
            self.events,
            self.interfaces,
            self.handlers,
            self.bindings,
        ])
    }
    pub(super) fn header_opening_cost(
        &self,
        nominal_keys: u64,
        raw_strings: u64,
    ) -> Result<super::definition_headers::OpeningCost, ProjectCommandError> {
        let mut c = super::definition_headers::Headers::opening_cost(
            self.graphs,
            self.locals,
            self.bindings,
        )?;
        let names = super::definition_headers::Headers::local_name_cost(
            self.locals,
            if self.locals == 0 { 0 } else { raw_strings },
        )?;
        c.stage = add(c.stage, names.stage)?;
        c.retained = add(c.retained, names.retained)?;
        let calls = super::definition_library_sources::CanonicalCalls::opening(
            usize::try_from(self.exact_refs).map_err(|_| invalid("callable proof count width"))?,
        )?;
        c.stage = add(c.stage, calls.stage)?;
        c.retained = add(c.retained, calls.retained)?;
        let library = super::definition_headers::Headers::library_cost(
            usize::try_from(self.libraries).map_err(|_| invalid("library import count width"))?,
        )?;
        c.stage = add(c.stage, library.stage)?;
        c.retained = add(c.retained, library.retained)?;
        let ids = super::definition_identities::Identities::cost(sum(&[
            1,
            self.graphs,
            self.locals,
            self.bindings,
            self.variables,
            self.events,
            self.handlers,
            self.interfaces,
            self.ports,
            self.types,
            self.fields,
            self.variants,
            self.imports,
            self.libraries,
        ])?)?;
        let meta = super::definition_metadata::Metadata::opening_cost(
            sum(&[
                self.graphs,
                self.locals,
                self.variables,
                self.interfaces,
                self.events,
                self.handlers,
                self.bindings,
            ])?,
            sum(&[
                self.variables,
                mul(self.interfaces, 3)?,
                mul(self.handlers, 4)?,
                nominal_keys,
            ])?,
        )?;
        let users = super::definition_node_users::NodeUsers::opening(
            self.nodes,
            self.imports,
            nominal_keys,
        )?;
        let signatures = super::definition_signatures::SignatureRows::cold_cost(self.ports)?;
        c.stage = sum(&[
            c.stage,
            ids.stage,
            meta.stage,
            users.stage,
            signatures.stage,
        ])?;
        c.retained = sum(&[
            c.retained,
            ids.retained,
            meta.retained,
            users.retained,
            signatures.retained,
        ])?;
        Ok(c)
    }
    fn text(&mut self, value: &str) -> Result<(), ProjectCommandError> {
        self.semantic_text = add(self.semantic_text, value.len() as u64)?;
        self.max_text = self.max_text.max(value.len() as u64);
        Ok(())
    }
    fn record(&mut self, kind: Record) -> Result<(), ProjectCommandError> {
        let value = match kind {
            Record::Graph => &mut self.graphs,
            Record::Node => &mut self.nodes,
            Record::Local => &mut self.locals,
            Record::Variable => &mut self.variables,
            Record::Binding => &mut self.bindings,
            Record::Event => &mut self.events,
            Record::Interface => &mut self.interfaces,
            Record::Handler => &mut self.handlers,
            Record::Import => &mut self.imports,
            Record::Type => &mut self.types,
            Record::TypeContract => &mut self.type_contracts,
            Record::Field => &mut self.fields,
            Record::Variant => &mut self.variants,
            Record::Library => &mut self.libraries,
            Record::Function => &mut self.functions,
            Record::Port => &mut self.ports,
            Record::CallablePort => &mut self.callable_ports,
            Record::ExactRef => &mut self.exact_refs,
            _ => return Ok(()),
        };
        *value = add(*value, 1)?;
        Ok(())
    }
    pub(super) fn library_lookup_upper(
        &self,
        profile_bytes: u64,
    ) -> Result<(u64, u64), ProjectCommandError> {
        let compare = |n: u64| -> Result<u64, ProjectCommandError> {
            let mut height = 1;
            let mut capacity = 11;
            while capacity < n {
                height = add(height, 1)?;
                capacity = capacity.saturating_mul(6).saturating_add(5);
            }
            mul(height + 1, 11)
        };
        Ok((
            sum(&[
                mul(
                    compare(self.libraries)?,
                    (2 * size_of::<blueprint_definition::LibraryImportId>()) as u64,
                )?,
                mul(compare(self.functions)?, mul(self.max_text, 2)?)?,
                mul(profile_bytes, 2)?,
                (size_of::<blueprint_definition::LibraryImport>()
                    + size_of::<blueprint_definition::function_library::CallableSpec>()
                    + size_of::<blueprint_definition::function_library::ExactCallableRef>())
                    as u64,
            ])?,
            0,
        ))
    }
    /// 只读已验证当前作者来源，不克隆 Definition、库、类型或属性树。
    pub(super) fn from_decoded(
        definition: &BlueprintDefinition,
    ) -> Result<Self, ProjectCommandError> {
        let mut result = Self::from_metadata(definition)?;
        result.graphs = definition.graphs.len() as u64;
        result.variables = definition.variables.len() as u64;
        result.bindings = definition.bindings.len() as u64;
        result.events = definition.events.len() as u64;
        result.interfaces = definition.interfaces.len() as u64;
        result.handlers = definition.handlers.len() as u64;
        for graph in &definition.graphs {
            result.nodes = add(result.nodes, graph.data.nodes.len() as u64)?;
            result.locals = add(result.locals, graph.locals.len() as u64)?;
        }
        for event in &definition.events {
            result.port_slice(&event.parameters)?;
        }
        for interface in &definition.interfaces {
            result.port_slice(&interface.inputs)?;
            result.port_slice(&interface.outputs)?;
        }
        Ok(result)
    }
    pub(super) fn from_metadata(
        definition: &BlueprintDefinition,
    ) -> Result<Self, ProjectCommandError> {
        let mut result = Self::default();
        result.imports = definition.imports.len() as u64;
        for ty in &definition.types {
            result.type_record(ty)?;
        }
        for library in &definition.library_imports {
            result.library(library)?;
        }
        for import in &definition.imports {
            result.port_slice(&import.signature.inputs)?;
            result.port_slice(&import.signature.outputs)?;
            for ty in &import.signature.required_types {
                result.type_record(ty)?;
            }
            result.type_contracts = add(
                result.type_contracts,
                import.signature.required_import_types.len() as u64,
            )?;
            for contract in &import.signature.required_import_types {
                for ty in &contract.types {
                    result.type_record(ty)?;
                }
            }
            for library in &import.signature.required_library_types {
                result.library(library)?;
            }
        }
        Ok(result)
    }
    pub(super) fn validation_counts(
        self,
    ) -> Result<(u64, u64, u64, u64, u64, u64), ProjectCommandError> {
        let declarations = sum(&[
            self.graphs,
            self.variables,
            self.locals,
            self.handlers,
            self.bindings,
            self.interfaces,
            self.events,
            self.imports,
            self.types,
            self.libraries,
        ])?;
        let source_fields = sum(&[
            self.fields,
            self.variants,
            self.functions,
            self.callable_ports,
            self.ports,
            self.exact_refs,
        ])?;
        Ok((
            self.nodes,
            declarations,
            source_fields,
            self.types,
            self.max_text,
            self.handlers,
        ))
    }
    /// Remove only the certified minimum contribution of an exactly matched
    /// earlier source. Upper maxima may stay above the resulting live maxima.
    pub(super) fn without_library_min(
        mut self,
        functions: u64,
        ports: u64,
        types: u64,
        fields: u64,
        variants: u64,
        exact: u64,
        semantic_text_min: u64,
    ) -> Result<Self, ProjectCommandError> {
        let sub = |a: u64, b: u64| {
            a.checked_sub(b)
                .ok_or_else(|| invalid("removed library source exceeds the measured inventory"))
        };
        self.libraries = sub(self.libraries, 1)?;
        self.functions = sub(self.functions, functions)?;
        self.callable_ports = sub(self.callable_ports, ports)?;
        self.types = sub(self.types, types)?;
        self.fields = sub(self.fields, fields)?;
        self.variants = sub(self.variants, variants)?;
        self.exact_refs = sub(self.exact_refs, exact)?;
        self.semantic_text = sub(self.semantic_text, semantic_text_min)?;
        Ok(self)
    }
    pub(super) fn without_retained_library(
        self,
        row: &blueprint_definition::LibraryImport,
    ) -> Result<Self, ProjectCommandError> {
        let mut exact = Self::default();
        exact.library(row)?;
        self.without_library_min(
            exact.functions,
            exact.callable_ports,
            exact.types,
            exact.fields,
            exact.variants,
            exact.exact_refs,
            exact.semantic_text,
        )
    }
    pub(super) fn with_incoming_library(
        mut self,
        functions: u64,
        ports: u64,
        types: u64,
        fields: u64,
        variants: u64,
        references: u64,
        text: u64,
    ) -> Result<Self, ProjectCommandError> {
        self.libraries = add(self.libraries, 1)?;
        self.functions = add(self.functions, functions)?;
        self.callable_ports = add(self.callable_ports, ports)?;
        self.types = add(self.types, types)?;
        self.fields = add(self.fields, fields)?;
        self.variants = add(self.variants, variants)?;
        self.exact_refs = add(self.exact_refs, references)?;
        self.semantic_text = add(self.semantic_text, text)?;
        self.max_text = self.max_text.max(text);
        Ok(self)
    }
    pub(super) fn callable_birth_dimensions(&self) -> (u64, u64, u64) {
        (self.callable_ports, self.semantic_text, self.max_text)
    }
    pub(super) fn type_members(self) -> Result<(u64, u64), ProjectCommandError> {
        Ok((self.types, add(self.fields, self.variants)?))
    }
    fn port_slice(
        &mut self,
        ports: &[blueprint_definition::PortDeclaration],
    ) -> Result<(), ProjectCommandError> {
        self.ports = add(self.ports, ports.len() as u64)?;
        for port in ports {
            self.text(&port.name)?;
        }
        Ok(())
    }
    fn type_record(
        &mut self,
        ty: &blueprint_definition::TypeDeclaration,
    ) -> Result<(), ProjectCommandError> {
        self.types = add(self.types, 1)?;
        match &ty.body {
            blueprint_definition::TypeDeclarationKind::Struct { fields } => {
                self.fields = add(self.fields, fields.len() as u64)?;
                for field in fields {
                    self.text(&field.name)?;
                }
            }
            blueprint_definition::TypeDeclarationKind::Enum { variants } => {
                self.variants = add(self.variants, variants.len() as u64)?;
                for variant in variants {
                    self.text(&variant.name)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn library(
        &mut self,
        library: &blueprint_definition::LibraryImport,
    ) -> Result<(), ProjectCommandError> {
        self.libraries = add(self.libraries, 1)?;
        self.functions = add(self.functions, library.library.functions.len() as u64)?;
        self.exact_refs = add(self.exact_refs, library.callables.len() as u64)?;
        for function in &library.library.functions {
            self.text(&function.id)?;
            self.text(&function.name)?;
            for port in function.inputs.iter().chain(&function.outputs) {
                self.callable_ports = add(self.callable_ports, 1)?;
                self.text(&port.key)?;
                self.text(&port.name)?;
            }
        }
        for reference in &library.callables {
            self.text(&reference.identity.function_id)?;
        }
        for ty in &library.library.types {
            self.type_record(ty)?;
        }
        Ok(())
    }
}

/// 来自已付 env 的真实声明和实际 Host 目录；不是模板数量或业务最长名字常量。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StaticHostSourceCounts {
    static_sources: u64,
    static_pins: u64,
    host_operations: u64,
    host_ports: u64,
    host_port_lists: u64,
    host_name_bytes: u64,
    max_host_name: u64,
    host_identity_text: u64,
}
impl StaticHostSourceCounts {
    pub(super) fn from_prepared_sources(
        registry: &[crate::semantics::BlueprintNodeDefinition],
        catalog: &blueprint::host_catalog::ActualCatalogMetrics,
    ) -> Result<Self, ProjectCommandError> {
        let mut static_pins = 0;
        for declaration in registry {
            static_pins = add(static_pins, declaration.ports.len() as u64)?;
        }
        Ok(Self {
            static_sources: registry.len() as u64,
            static_pins,
            host_operations: catalog.operations,
            host_ports: catalog.ports,
            host_port_lists: catalog.port_lists,
            host_name_bytes: catalog.port_name_bytes,
            max_host_name: catalog.max_port_name_bytes,
            // ActualCatalogMetrics.identity_work 是同一次真实 identity 的双侧 namespace 比较。
            host_identity_text: catalog.identity_work,
        })
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CacheConstructionUpper {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
}
/// 覆盖目前所有缓存 entry/owner 的通用布局；不是节点/函数专用 profile。
/// 私有 enum locator 与完整 PinType 都在这个实际 Rust 布局组合内；未来布局改动要重新验真实 charge。
#[allow(dead_code)] // Fields define the exact size_of::<CacheEntryLayout>() layout bound
struct CacheEntryLayout(
    SignatureSliceKey,
    SignatureSliceMeasure,
    PinType,
    String,
    [usize; 4],
);

// SignatureMetrics has thirteen trees, ResolvedHostSignatures has one, and
// node_graphs and entry_events each have one during construction.
const FIXED_CACHE_TREES: u64 = 16;

fn map_node_width() -> Result<u64, ProjectCommandError> {
    sum(&[
        mul(11, size_of::<CacheEntryLayout>() as u64)?,
        mul(12, size_of::<usize>() as u64)?,
        256,
    ])
}

fn map_allocations(appends: u64, nonempty_trees: u64) -> u64 {
    let roots = appends.min(nonempty_trees);
    // Rust's B-tree has at least five keys in each non-root node. After
    // insertion, each nonempty root has at least one key. Insertion retains
    // every prior node when it splits or grows a root, so the final node count
    // also bounds cumulative allocation. Sum over tree lifetimes, including
    // each temporary tree before it is consumed. Appends can repeat keys.
    roots + (appends - roots) / 5
}

fn identity_width() -> u64 {
    struct Count(usize);
    impl fmt::Write for Count {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.0 += s.len();
            Ok(())
        }
    }
    fn length(value: impl fmt::Display) -> usize {
        let mut out = Count(0);
        fmt::write(&mut out, format_args!("{value}")).expect("counting formatter");
        out.0
    }
    let id = cell_id::CellId::from_bytes([1; 16]).expect("non-nil");
    [
        length(NodeId::from_raw(id)),
        length(GraphId::from_raw(id)),
        length(blueprint_definition::LocalVariableId::from_raw(id)),
        length(blueprint_definition::VariableId::from_raw(id)),
        length(blueprint_definition::ExportId::from_raw(id)),
        length(blueprint_definition::EventId::from_raw(id)),
        length(blueprint_definition::BindingId::from_raw(id)),
        length(blueprint_definition::ImportId::from_raw(id)),
        length(blueprint_definition::LibraryImportId::from_raw(id)),
        length(blueprint_definition::TypeId::from_raw(id)),
        length(blueprint_definition::FieldId::from_raw(id)),
        length(blueprint_definition::VariantId::from_raw(id)),
        length(blueprint_definition::PortId::from_raw(id)),
    ]
    .into_iter()
    .max()
    .unwrap_or(0) as u64
}
pub(super) fn cache_upper(
    counts: DecodedSignatureCounts,
    source: StaticHostSourceCounts,
) -> Result<CacheConstructionUpper, ProjectCommandError> {
    let records = sum(&[
        counts.graphs,
        counts.nodes,
        counts.locals,
        counts.variables,
        counts.bindings,
        counts.events,
        counts.interfaces,
        counts.handlers,
        counts.imports,
        counts.types,
        counts.type_contracts,
        counts.fields,
        counts.variants,
        counts.libraries,
        counts.functions,
        counts.ports,
        counts.callable_ports,
        counts.exact_refs,
        1,
    ])?;
    let entries = sum(&[counts.events, counts.handlers])?;
    let parameter_appends = mul(counts.ports, add(counts.handlers, 1)?)?;
    let sources = sum(&[
        source.static_sources,
        counts.events,
        mul(2, counts.interfaces)?,
        mul(2, counts.imports)?,
        mul(2, counts.functions)?,
        counts.types,
        source.host_port_lists,
        1,
    ])?;
    let map_appends = sum(&[
        records,
        mul(2, parameter_appends)?,
        mul(4, entries)?,
        mul(2, counts.functions)?,
        counts.exact_refs,
        sources,
        source.host_operations,
    ])?;
    let scans = sum(&[
        counts.functions, // one creation-metric numeric pass in the existing loop
        source.static_sources,
        source.static_pins,
        counts.ports,
        counts.callable_ports,
        counts.fields,
        source.host_ports,
        mul(counts.ports, entries)?,
        mul(counts.types, add(records, 1)?)?,
        records,
    ])?;
    let text = sum(&[
        mul(counts.semantic_text, add(mul(2, entries)?, 4)?)?,
        mul(2, source.host_name_bytes)?,
        source.host_identity_text,
    ])?;
    let key = counts
        .max_text
        .max(source.max_host_name)
        .max(mul(identity_width(), 4)?);
    let mut height = 1u64;
    let mut capacity = 11u64;
    while capacity < map_appends {
        height = add(height, 1)?;
        capacity = capacity
            .checked_mul(6)
            .and_then(|v| v.checked_add(5))
            .unwrap_or(u64::MAX);
    }
    let trees = sum(&[
        FIXED_CACHE_TREES,
        entries, // One nested entry_events set per distinct graph and entry.
        mul(2, counts.libraries)?, // A functions map and exact-match map per library.
    ])?;
    let node = map_node_width()?;
    let index_native = mul(map_allocations(map_appends, trees), node)?;
    // Keep the previous Work upper for compare and movement along the path,
    // plus the two previous per-append index terms in the Work sum.
    let index_work = mul(mul(map_appends, node)?, add(height, 3)?)?;
    let prefix_slots = add(source.static_pins, source.static_sources)?;
    let prefix = sum(&[
        mul(prefix_slots, size_of::<SignatureShape>() as u64)?,
        mul(
            source.static_sources,
            (size_of::<Vec<SignatureShape>>() + 2 * size_of::<usize>()) as u64,
        )?,
    ])?;
    let owner = mul(
        sources,
        (size_of::<CacheEntryLayout>() + 2 * size_of::<usize>()) as u64,
    )?;
    let shared_headers = (size_of::<super::signature_metrics::SignatureMetrics>()
        + size_of::<super::signature_metrics::ResolvedHostSignatures>()
        + 4 * size_of::<usize>()) as u64;
    let discovery = mul(
        mul(counts.types, add(counts.type_contracts, 1)?)?,
        size_of::<blueprint_definition::DeclarationSource>() as u64,
    )?;
    let resident_payload = sum(&[
        prefix,
        owner,
        counts.semantic_text,
        source.host_identity_text,
        shared_headers,
    ])?;
    let stage_payload = sum(&[
        prefix,
        owner,
        mul(2, counts.semantic_text)?,
        source.host_identity_text,
        discovery,
        shared_headers,
        mul(counts.functions, 256)?,
        counts.semantic_text,
    ])?;
    let work = sum(&[
        mul(map_appends, mul(add(height, 1)?, add(key, 1)?)?)?,
        mul(scans, size_of::<CacheEntryLayout>() as u64)?,
        mul(text, 2)?,
        mul(
            counts.functions,
            node_budget::library_creation_measure_work(0)?,
        )?,
        mul(counts.semantic_text, 32)?,
        // Two actual measured signature slices per callable. BTree lookup uses
        // the same source-key dimensions and height as the original cache.
        mul(
            counts.functions,
            mul(
                2 * (height + 1),
                (2 * size_of::<SignatureSliceKey>()) as u64,
            )?,
        )?,
        index_work,
        stage_payload,
        resident_payload,
    ])?;
    Ok(CacheConstructionUpper {
        work_units: work,
        staged_bytes: add(index_native, stage_payload)?,
        resident_bytes: add(index_native, resident_payload)?,
    })
}

/// 只enforce原opening已锁定的cache子项，不持Budget、不退款、不增加额度。
/// 调用方必须先确认decoded upper不超过raw opening中的同一子upper。
pub(super) struct ConstructionMeter {
    upper: CacheConstructionUpper,
    used: CacheConstructionUpper,
    key_bytes: u64,
    map_appends: u64,
    nonempty_trees: u64,
}
impl ConstructionMeter {
    pub(super) fn new(
        counts: DecodedSignatureCounts,
        sources: StaticHostSourceCounts,
    ) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            upper: cache_upper(counts, sources)?,
            used: CacheConstructionUpper::default(),
            key_bytes: counts
                .max_text
                .max(sources.max_host_name)
                .max(mul(identity_width(), 4)?),
            map_appends: 0,
            nonempty_trees: 0,
        })
    }
    pub(super) fn upper(&self) -> CacheConstructionUpper {
        self.upper
    }
    pub(super) fn reserve(
        &mut self,
        cost: super::signature_metrics::SignatureCacheCharge,
    ) -> Result<(), ProjectCommandError> {
        let mut next = self.used;
        let mut appends = self.map_appends;
        let mut trees = self.nonempty_trees;
        if cost.map_entry_native != 0 {
            if cost.map_entry_native > size_of::<CacheEntryLayout>() {
                return Err(invalid(
                    "signature cache tree entry exceeds its reserved layout",
                ));
            }
            let mut height = 1u64;
            let mut capacity = 11u64;
            while capacity < cost.map_len_after as u64 {
                height = add(height, 1)?;
                capacity = capacity
                    .checked_mul(6)
                    .and_then(|v| v.checked_add(5))
                    .unwrap_or(u64::MAX);
            }
            let previous = map_allocations(appends, trees);
            appends = add(appends, 1)?;
            // charge is made before insertion into this map. An empty
            // instance needs a root, including a new temporary map.
            trees = add(trees, u64::from(cost.map_len_after == 1))?;
            let bytes = mul(
                map_allocations(appends, trees) - previous,
                map_node_width()?,
            )?;
            next.staged_bytes = add(next.staged_bytes, bytes)?;
            next.resident_bytes = add(next.resident_bytes, bytes)?;
            next.work_units = add(
                next.work_units,
                mul(add(height, 1)?, add(self.key_bytes, 1)?)?,
            )?;
        }
        next.staged_bytes = sum(&[
            next.staged_bytes,
            cost.owned_text_bytes as u64,
            cost.owner_native as u64,
            cost.temporary_native as u64,
        ])?;
        next.resident_bytes = sum(&[
            next.resident_bytes,
            cost.owned_text_bytes as u64,
            cost.owner_native as u64,
        ])?;
        next.work_units = sum(&[
            next.work_units,
            cost.work_units,
            mul(
                cost.source_visits as u64,
                size_of::<CacheEntryLayout>() as u64,
            )?,
            mul(cost.text_visits as u64, 2)?,
            cost.owned_text_bytes as u64,
            cost.owner_native as u64,
        ])?;
        if next.work_units > self.upper.work_units
            || next.staged_bytes > self.upper.staged_bytes
            || next.resident_bytes > self.upper.resident_bytes
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "signature cache construction exceeds its original opening sub-bound",
            ));
        }
        self.used = next;
        self.map_appends = appends;
        self.nonempty_trees = trees;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
enum Record {
    Program,
    Attachment,
    Source,
    Definition,
    Graph,
    GraphData,
    Node,
    Local,
    Variable,
    Binding,
    Event,
    Interface,
    Handler,
    Import,
    Signature,
    Type,
    TypeBody,
    TypeContract,
    Field,
    Variant,
    Library,
    LibrarySpec,
    Function,
    Port,
    CallablePort,
    ExactRef,
    CallableIdentity,
}
#[derive(Clone, Copy)]
enum Place {
    Record(Record),
    List(Record),
    Text,
    Skip,
}
impl Place {
    fn field(self, key: &str) -> Self {
        use Record::*;
        match self {
            Self::Record(Program) => match key {
                "attachment" => Self::Record(Attachment),
                _ => Self::Skip,
            },
            Self::Record(Attachment) => match key {
                "source" => Self::Record(Source),
                _ => Self::Skip,
            },
            Self::Record(Source) => match key {
                "definition" => Self::Record(Definition),
                _ => Self::Skip,
            },
            Self::Record(Definition) => match key {
                "graphs" => Self::List(Graph),
                "variables" => Self::List(Variable),
                "events" => Self::List(Event),
                "interfaces" => Self::List(Interface),
                "handlers" => Self::List(Handler),
                "bindings" => Self::List(Binding),
                "imports" => Self::List(Import),
                "types" => Self::List(Type),
                "library_imports" => Self::List(Library),
                _ => Self::Skip,
            },
            Self::Record(Graph) => match key {
                "locals" => Self::List(Local),
                "data" => Self::Record(GraphData),
                _ => Self::Skip,
            },
            Self::Record(GraphData) => match key {
                "nodes" => Self::List(Node),
                _ => Self::Skip,
            },
            Self::Record(Event) => match key {
                "parameters" => Self::List(Port),
                _ => Self::Skip,
            },
            Self::Record(Interface) => match key {
                "inputs" | "outputs" => Self::List(Port),
                _ => Self::Skip,
            },
            Self::Record(Import) => match key {
                "signature" => Self::Record(Signature),
                _ => Self::Skip,
            },
            Self::Record(Signature) => match key {
                "inputs" | "outputs" => Self::List(Port),
                "required_types" => Self::List(Type),
                "required_import_types" => Self::List(TypeContract),
                "required_library_types" => Self::List(Library),
                _ => Self::Skip,
            },
            Self::Record(TypeContract) => match key {
                "types" => Self::List(Type),
                _ => Self::Skip,
            },
            Self::Record(Type) => match key {
                "body" => Self::Record(TypeBody),
                _ => Self::Skip,
            },
            Self::Record(TypeBody) => match key {
                "fields" => Self::List(Field),
                "variants" => Self::List(Variant),
                _ => Self::Skip,
            },
            Self::Record(Field | Variant | Port) => match key {
                "name" => Self::Text,
                _ => Self::Skip,
            },
            Self::Record(Library) => match key {
                "library" => Self::Record(LibrarySpec),
                "callables" => Self::List(ExactRef),
                _ => Self::Skip,
            },
            Self::Record(LibrarySpec) => match key {
                "functions" => Self::List(Function),
                "types" => Self::List(Type),
                _ => Self::Skip,
            },
            Self::Record(Function) => match key {
                "id" | "name" => Self::Text,
                "inputs" | "outputs" => Self::List(CallablePort),
                _ => Self::Skip,
            },
            Self::Record(CallablePort) => match key {
                "key" | "name" => Self::Text,
                _ => Self::Skip,
            },
            Self::Record(ExactRef) => match key {
                "identity" => Self::Record(CallableIdentity),
                _ => Self::Skip,
            },
            Self::Record(CallableIdentity) => match key {
                "function_id" => Self::Text,
                _ => Self::Skip,
            },
            _ => Self::Skip,
        }
    }
    fn position(self, index: usize) -> Self {
        use Record::*;
        let fields: &[&str] = match self {
            Self::Record(Program) => &["schema_id", "schema_version", "attachment", "main_graph"],
            Self::Record(Attachment) => &["slot_id", "source", "slot"],
            Self::Record(Definition) => &[
                "types",
                "id",
                "graphs",
                "main_event_graph",
                "variables",
                "events",
                "interfaces",
                "handlers",
                "bindings",
                "imports",
                "library_imports",
            ],
            Self::Record(Graph) => &["locals", "id", "name", "data"],
            Self::Record(GraphData) => &["nodes", "connections", "presentation"],
            Self::Record(Event) => &["host_event", "entry", "id", "name", "parameters"],
            Self::Record(Interface) => &[
                "id",
                "name",
                "kind",
                "purity",
                "visibility",
                "inputs",
                "outputs",
                "graph",
                "variable",
                "event",
            ],
            Self::Record(Import) => &["id", "name", "binding", "signature"],
            Self::Record(Signature) => &[
                "required_library_types",
                "required_import_types",
                "declaration_source",
                "required_types",
                "qualified",
                "kind",
                "inputs",
                "outputs",
            ],
            Self::Record(TypeContract) => &["import", "source", "types"],
            Self::Record(Type) => &["id", "name", "body"],
            Self::Record(Field) => &["id", "name", "data_type", "numeric"],
            Self::Record(Variant) => &["id", "name"],
            Self::Record(Port) => &["id", "name", "data_type"],
            Self::Record(Library) => &[
                "reference_owner",
                "id",
                "library",
                "callables",
                "package_source",
            ],
            Self::Record(LibrarySpec) => &[
                "schema_id",
                "schema_version",
                "id",
                "namespace",
                "version",
                "name",
                "description",
                "functions",
                "types",
            ],
            Self::Record(Function) => &[
                "id",
                "version",
                "name",
                "category",
                "description",
                "effect",
                "call_kind",
                "determinism",
                "query_epoch",
                "state_model",
                "host_context",
                "inputs",
                "parameters",
                "outputs",
                "capabilities",
                "errors",
            ],
            Self::Record(CallablePort) => &["key", "name", "value_type", "default", "constraints"],
            Self::Record(ExactRef) => &["identity", "implementation"],
            Self::Record(CallableIdentity) => &[
                "library",
                "function_id",
                "contract_version",
                "contract_digest",
            ],
            _ => &[],
        };
        fields.get(index).map_or(Self::Skip, |key| self.field(key))
    }
}
struct Key<'a> {
    place: Place,
    child: &'a mut Place,
}
impl<'de> DeserializeSeed<'de> for Key<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for Key<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("schema field name")
    }
    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<(), E> {
        *self.child = self.place.field(key);
        Ok(())
    }
}
struct Seed<'a> {
    place: Place,
    counts: &'a mut DecodedSignatureCounts,
}
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        if matches!(self.place, Place::Skip) {
            IgnoredAny::deserialize(d).map(|_| ())
        } else {
            d.deserialize_any(self)
        }
    }
}
impl<'de> Visitor<'de> for Seed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("borrowed signature source shape")
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<(), E> {
        if matches!(self.place, Place::Text) {
            self.counts.text(value).map_err(E::custom)?;
        }
        Ok(())
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        if let Place::Record(kind) = self.place {
            self.counts.record(kind).map_err(serde::de::Error::custom)?;
        }
        loop {
            let mut child = Place::Skip;
            if map
                .next_key_seed(Key {
                    place: self.place,
                    child: &mut child,
                })?
                .is_none()
            {
                break;
            }
            map.next_value_seed(Seed {
                place: child,
                counts: self.counts,
            })?;
        }
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        if let Place::Record(kind) = self.place {
            self.counts.record(kind).map_err(serde::de::Error::custom)?;
        }
        let mut index = 0;
        loop {
            let child = match self.place {
                Place::List(kind) => Place::Record(kind),
                _ => self.place.position(index),
            };
            if seq
                .next_element_seed(Seed {
                    place: child,
                    counts: self.counts,
                })?
                .is_none()
            {
                break;
            }
            index += 1;
        }
        Ok(())
    }
}
/// 仅计量，不授予接受性；完整 decoder 仍校验 schema/字段/身份/来源。
/// 调用者须先用原 opening sink 预付 JSON scanner 的 raw-size scratch/work。
pub(super) fn raw_program_counts_after_scan_reservation(
    bytes: &[u8],
) -> Result<DecodedSignatureCounts, ProjectCommandError> {
    raw_counts(bytes, Place::Record(Record::Program))
}
pub(super) fn raw_definition_counts_after_scan_reservation(
    bytes: &[u8],
) -> Result<DecodedSignatureCounts, ProjectCommandError> {
    raw_counts(bytes, Place::Record(Record::Definition))
}
fn raw_counts(bytes: &[u8], place: Place) -> Result<DecodedSignatureCounts, ProjectCommandError> {
    let mut counts = DecodedSignatureCounts::default();
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    Seed {
        place,
        counts: &mut counts,
    }
    .deserialize(&mut decoder)
    .map_err(|e| invalid(e.to_string()))?;
    decoder.end().map_err(|e| invalid(e.to_string()))?;
    Ok(counts)
}

// 序列字段映射与本次 schema 绑定；新增作者字段时不能默默沿用旧位置。
const _: fn(BlueprintDefinition) = |BlueprintDefinition {
                                        types: _,
                                        id: _,
                                        graphs: _,
                                        main_event_graph: _,
                                        variables: _,
                                        events: _,
                                        interfaces: _,
                                        handlers: _,
                                        bindings: _,
                                        imports: _,
                                        library_imports: _,
                                    }| {};
const _: fn(blueprint_definition::GraphDefinition) =
    |blueprint_definition::GraphDefinition {
         locals: _,
         id: _,
         name: _,
         data: _,
     }| {};
const _: fn(blueprint_definition::GraphData) = |blueprint_definition::GraphData {
                                                    nodes: _,
                                                    connections: _,
                                                    presentation: _,
                                                }| {};
const _: fn(BlueprintProgramDocument) = |BlueprintProgramDocument {
                                             schema_id: _,
                                             schema_version: _,
                                             attachment: _,
                                             main_graph: _,
                                         }| {};

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_definition::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn fixture(with_library: bool) -> BlueprintDefinition {
        let mut ids = SequenceIdGenerator::new(96_100_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let node = NodeData::new(ids.generate(), NodeTemplate::Float);
        definition.graphs.push(GraphDefinition {
            locals: Vec::new(),
            id: graph,
            name: "Main".into(),
            data: GraphData::default(),
        });
        definition.graphs[0].data.push_node(node, [0., 0.]);
        definition.events.push(EventDeclaration {
            host_event: None,
            entry: None,
            id: ids.generate(),
            name: "Custom".into(),
            parameters: vec![PortDeclaration {
                id: ids.generate(),
                name: "值\nValue".into(),
                data_type: PinType::Number,
            }],
        });
        if with_library {
            use blueprint_definition::function_library::*;
            let library: LibrarySpec = serde_json::from_str(include_str!(
                "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
            ))
            .unwrap();
            let reference = ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: library.functions[0].id.clone(),
                    contract_version: library.functions[0].version.clone(),
                    contract_digest: format!("sha256:{}", "c".repeat(64)),
                },
                implementation: ImplementationRef::Builtin {
                    implementation_release: "counter-fixture".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                },
            };
            definition.library_imports.push(LibraryImport {
                reference_owner: None,
                id: ids.generate(),
                library,
                callables: vec![reference],
                package_source: None,
            });
        }
        definition
    }
    fn seq_definition(definition: &BlueprintDefinition) -> serde_json::Value {
        let value = serde_json::to_value(definition).unwrap();
        let graph = &value["graphs"][0];
        let nodes = graph["data"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| {
                serde_json::json!([
                    node["id"],
                    node["template"],
                    node["title"],
                    node["enabled"],
                    node["property"],
                    node["format_text_arguments"],
                    node["pins"]
                ])
            })
            .collect::<Vec<_>>();
        // GraphData.presentation 与 NodeData.dynamic_pins 缺省；其余尾部 Definition 字段缺省。
        serde_json::json!([
            [],
            value["id"],
            [[[], graph["id"], graph["name"], [nodes, []]]],
            null,
            [],
            value["events"]
        ])
    }
    fn normalize_uuid_spelling(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(text) => {
                if let Some((prefix, id)) = text.split_once(':') {
                    if prefix.starts_with("bp") && id.parse::<cell_id::CellId>().is_ok() {
                        *text = format!("{prefix}:{}", id.replace('-', "").to_uppercase());
                    }
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    normalize_uuid_spelling(value)
                }
            }
            serde_json::Value::Object(values) => {
                for value in values.values_mut() {
                    normalize_uuid_spelling(value)
                }
            }
            _ => {}
        }
    }
    fn sources() -> StaticHostSourceCounts {
        let registry = crate::semantics::BlueprintNodeRegistry::new();
        StaticHostSourceCounts::from_prepared_sources(
            registry.definitions(),
            &blueprint::host_catalog::ActualCatalogMetrics::default(),
        )
        .unwrap()
    }
    #[test]
    fn raw_map_and_accepted_struct_sequences_share_decoded_counts_and_cache_upper() {
        let definition = fixture(false);
        let expected = DecodedSignatureCounts::from_decoded(&definition).unwrap();
        let map = serde_json::to_vec(&definition).unwrap();
        let seq = serde_json::to_vec(&seq_definition(&definition)).unwrap();
        let decoded_seq: BlueprintDefinition = serde_json::from_slice(&seq).unwrap();
        assert_eq!(
            DecodedSignatureCounts::from_decoded(&decoded_seq).unwrap(),
            expected
        );
        let raw_map = raw_definition_counts_after_scan_reservation(&map).unwrap();
        let raw_seq = raw_definition_counts_after_scan_reservation(&seq).unwrap();
        assert_eq!(raw_map, expected);
        assert_eq!(raw_seq, expected);
        assert_eq!(
            cache_upper(raw_map, sources()).unwrap(),
            cache_upper(
                DecodedSignatureCounts::from_decoded(&decoded_seq).unwrap(),
                sources()
            )
            .unwrap()
        );
    }
    #[test]
    fn escaped_semantic_text_and_short_uuid_spellings_cannot_discount_cache_predecode() {
        let definition = fixture(true);
        let expected = DecodedSignatureCounts::from_decoded(&definition).unwrap();
        let mut alternate = serde_json::to_value(&definition).unwrap();
        normalize_uuid_spelling(&mut alternate);
        let raw = serde_json::to_string(&alternate)
            .unwrap()
            .replace("值", "\\u503c");
        let decoded: BlueprintDefinition = serde_json::from_str(&raw).unwrap();
        assert_eq!(decoded, definition);
        assert_eq!(
            raw_definition_counts_after_scan_reservation(raw.as_bytes()).unwrap(),
            expected
        );
        assert_eq!(
            cache_upper(expected, sources()).unwrap(),
            cache_upper(
                DecodedSignatureCounts::from_decoded(&decoded).unwrap(),
                sources()
            )
            .unwrap()
        );
        assert!(identity_width() >= LibraryImportId::PREFIX.len() as u64 + 1 + 36);
    }
    #[test]
    fn inline_program_map_and_sequence_navigation_preserves_counts() {
        let definition = fixture(false);
        let mut ids = SequenceIdGenerator::new(96_200_000);
        let asset = ids.generate();
        let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        document.main_graph = definition.graphs[0].id;
        *document.attachment.inline_definition_mut().unwrap() = definition.clone();
        let expected = DecodedSignatureCounts::from_decoded(&definition).unwrap();
        let map = serde_json::to_vec(&document).unwrap();
        assert_eq!(
            raw_program_counts_after_scan_reservation(&map).unwrap(),
            expected
        );
        let value = serde_json::to_value(&document).unwrap();
        let mut attachment = value["attachment"].clone();
        attachment["source"]["definition"] = seq_definition(&definition);
        let seq = serde_json::json!([
            value["schema_id"],
            value["schema_version"],
            [
                attachment["slot_id"],
                attachment["source"],
                attachment["slot"]
            ],
            value["main_graph"]
        ]);
        let bytes = serde_json::to_vec(&seq).unwrap();
        let decoded: BlueprintProgramDocument = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            DecodedSignatureCounts::from_decoded(decoded.attachment.inline_definition().unwrap())
                .unwrap(),
            expected
        );
        assert_eq!(
            raw_program_counts_after_scan_reservation(&bytes).unwrap(),
            expected
        );
    }
    #[test]
    fn decoded_shape_upper_covers_real_constructor_charges_without_retained_base_duplication() {
        use super::super::signature_metrics::{
            ResolvedHostSignatures, SignatureCacheCharge, SignatureMetrics,
        };
        let mut definition = fixture(true);
        let original = cache_upper(
            DecodedSignatureCounts::from_decoded(&definition).unwrap(),
            sources(),
        )
        .unwrap();
        let mut ids = SequenceIdGenerator::new(96_300_000);
        for _ in 0..160 {
            definition.graphs[0]
                .data
                .push_node(NodeData::new(ids.generate(), NodeTemplate::Float), [0., 0.]);
        }
        let counts = DecodedSignatureCounts::from_decoded(&definition).unwrap();
        let upper = cache_upper(counts, sources()).unwrap();
        // The new locators go into an existing tree. Adding 160 attempts
        // increases the minimum-occupancy upper by exactly 32 nodes.
        let appended_nodes = 32 * map_node_width().unwrap();
        assert_eq!(upper.staged_bytes - original.staged_bytes, appended_nodes);
        assert_eq!(
            upper.resident_bytes - original.resident_bytes,
            appended_nodes,
        );
        let base = Arc::new(Base {
            asset: ids.generate(),
            document: Document::Definition(definition),
            original: super::super::OriginalBytes::Owned(Vec::new()),
            locations: BTreeMap::new(),
            initial_nodes: NodeTables::default(),
            initial_wires: None,
            required_enabled: BTreeSet::new(),
            references: Vec::new(),
            registry: Arc::new(crate::semantics::BlueprintNodeRegistry::new()),
            retained_native: 0,
            author_document_native: 0,
            create_profiles: node_budget::CreateProfiles::default(),
            environment: None,
        });
        let mut actual = CacheConstructionUpper::default();
        let mut inserts = 0;
        let mut roots = 0;
        let mut production = ConstructionMeter::new(counts, sources()).unwrap();
        assert_eq!(production.upper(), upper);
        let mut reserve = |cost: SignatureCacheCharge| -> Result<(), ProjectCommandError> {
            production.reserve(cost)?;
            let mut height = 1usize;
            let mut capacity = 11usize;
            while capacity < cost.map_len_after {
                height += 1;
                capacity = capacity.saturating_mul(6).saturating_add(5);
            }
            if cost.map_entry_native != 0 {
                let before = (inserts + 4 * roots) / 5;
                inserts += 1;
                roots += u64::from(cost.map_len_after == 1);
                let after = (inserts + 4 * roots) / 5;
                let bytes = mul(after - before, map_node_width()?)?;
                actual.staged_bytes = add(actual.staged_bytes, bytes)?;
                actual.resident_bytes = add(actual.resident_bytes, bytes)?;
                actual.work_units = add(
                    actual.work_units,
                    mul(
                        (height + 1) as u64,
                        add(counts.max_text.max(identity_width() * 4), 1)?,
                    )?,
                )?;
            }
            actual.staged_bytes = sum(&[
                actual.staged_bytes,
                cost.owned_text_bytes as u64,
                cost.owner_native as u64,
                cost.temporary_native as u64,
            ])?;
            actual.resident_bytes = sum(&[
                actual.resident_bytes,
                cost.owned_text_bytes as u64,
                cost.owner_native as u64,
            ])?;
            actual.work_units = sum(&[
                actual.work_units,
                cost.work_units,
                mul(
                    cost.source_visits as u64,
                    size_of::<CacheEntryLayout>() as u64,
                )?,
                mul(cost.text_visits as u64, 2)?,
                cost.owned_text_bytes as u64,
                cost.owner_native as u64,
            ])?;
            assert!(actual.work_units <= upper.work_units);
            assert!(actual.staged_bytes <= upper.staged_bytes);
            assert!(actual.resident_bytes <= upper.resident_bytes);
            Ok(())
        };
        let build = || {
            let hosts = ResolvedHostSignatures::from_prepared_catalog(
                base.clone(),
                blueprint::host_catalog::HostCatalogIdentity {
                    namespace: "",
                    generation: 1,
                    schema: 1,
                    rules: 1,
                },
                Arc::from(Vec::<blueprint::HostOperationSpec>::new()),
                Vec::new(),
                &mut reserve,
            )
            .unwrap();
            SignatureMetrics::cold_from_base(base, hosts, &mut reserve).unwrap()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let cache = {
            use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_allocated_bytes;
            let (cache, allocations, allocated) = measured_allocated_bytes(build);
            assert!(allocations > 0);
            assert!(
                allocated as u64 <= upper.staged_bytes,
                "native construction allocated {allocated} bytes, quote {upper:?}"
            );
            cache
        };
        #[cfg(target_arch = "wasm32")]
        let cache = build();
        cache.visit_layouts(|_, width| assert!(width <= size_of::<CacheEntryLayout>()));
        assert!(cache.retained_inline_native() as u64 <= upper.resident_bytes);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn insertion_prefixes_cover_cumulative_tree_allocations() {
        use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_allocated_bytes;

        for stop in [0, 1, 11, 19, 61, 100, 300, u64::MAX] {
            let ((attempts, trees), allocations, allocated) = measured_allocated_bytes(|| {
                let mut attempts = 0;
                let mut trees = 0;
                // Each independent temporary map is dropped after its last
                // insert. Repeated keys and an aborted prefix remain paid.
                for len in [0, 1, 35, 23, 116, 540] {
                    let mut map = BTreeMap::<u64, u64>::new();
                    for i in 0..len {
                        if attempts == stop {
                            return (attempts, trees);
                        }
                        trees += u64::from(map.is_empty());
                        attempts += 1;
                        map.entry(i * 37 % (len / 2 + 1)).or_insert(i);
                    }
                }
                (attempts, trees)
            });
            let nodes = map_allocations(attempts, trees);
            assert!(
                allocations as u64 <= nodes,
                "{allocations} allocations exceed {nodes} nodes after {attempts} attempts in {trees} trees"
            );
            assert!(allocated as u64 <= nodes * map_node_width().unwrap());
        }
    }
    #[test]
    fn arithmetic_overflow_rejects_and_cache_counts_have_no_raw_byte_credit() {
        assert!(
            cache_upper(
                DecodedSignatureCounts {
                    nodes: u64::MAX,
                    ..Default::default()
                },
                sources()
            )
            .is_err()
        );
        let definition = fixture(false);
        let compact = serde_json::to_vec(&definition).unwrap();
        let pretty = serde_json::to_vec_pretty(&definition).unwrap();
        assert_ne!(compact.len(), pretty.len());
        assert_eq!(
            raw_definition_counts_after_scan_reservation(&compact).unwrap(),
            raw_definition_counts_after_scan_reservation(&pretty).unwrap()
        );
    }
}
