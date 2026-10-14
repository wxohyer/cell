//! Complete nominal type provenance. Constructing a source is not authorization;
//! the Runtime/compiler must match a trusted frozen catalog before accepting it.
use crate::{DefinitionSourceKey, TypeTable, ValueType};
use blueprint_definition::{
    LibraryPackageSource,
    function_library::{LibraryIdentity, LibraryTarget},
};
use std::{
    cmp::Ordering,
    hash::{Hash, Hasher},
    sync::Arc,
};

struct SourceAllocations {
    seen: [usize; 4096],
    count: usize,
}
impl Default for SourceAllocations {
    fn default() -> Self {
        Self {
            seen: [0; 4096],
            count: 0,
        }
    }
}
impl SourceAllocations {
    fn insert(&mut self, pointer: usize) -> Result<bool, String> {
        if self.seen[..self.count].contains(&pointer) {
            return Ok(false);
        }
        if self.count == self.seen.len() {
            return Err("source allocation count budget exceeded".into());
        }
        self.seen[self.count] = pointer;
        self.count += 1;
        Ok(true)
    }
}
pub const MAX_LIBRARY_TYPE_SOURCE_BYTES: usize = 2048;
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum LibraryTypePublication {
    Builtin {
        release: String,
        targets: Vec<LibraryTarget>,
    },
    Wasm {
        package_digest: String,
    },
}
impl Hash for LibraryTypePublication {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Builtin { release, targets } => {
                0u8.hash(state);
                release.hash(state);
                targets.len().hash(state);
                for target in targets {
                    match target {
                        LibraryTarget::Native => 0u8,
                        LibraryTarget::Web => 1u8,
                    }
                    .hash(state);
                }
            }
            Self::Wasm { package_digest } => {
                1u8.hash(state);
                package_digest.hash(state);
            }
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryTypeSource {
    identity: LibraryIdentity,
    contract_version: String,
    contract_digest: String,
    publication: LibraryTypePublication,
    package_source: Option<LibraryPackageSource>,
}
impl LibraryTypeSource {
    pub fn new(
        identity: LibraryIdentity,
        contract_version: String,
        contract_digest: String,
        mut publication: LibraryTypePublication,
        package_source: Option<LibraryPackageSource>,
    ) -> Result<Arc<Self>, String> {
        if identity.id.capacity() > 128 || identity.version.capacity() > 64 {
            return Err("library type identity allocation budget exceeded".into());
        }
        identity.validate().map_err(|error| error.to_string())?;
        if contract_version != "1" || contract_version.capacity() > 1 {
            return Err("unsupported library type contract version".into());
        }
        check_digest(&contract_digest)?;
        match &mut publication {
            LibraryTypePublication::Builtin { release, targets } => {
                if package_source.is_some()
                    || release.is_empty()
                    || release.capacity() > 128
                    || !release
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    || targets.is_empty()
                    || targets.len() > 2
                    || targets.capacity() > 2
                {
                    return Err("library type source has invalid builtin publication".into());
                }
                targets.sort();
                if targets.windows(2).any(|pair| pair[0] == pair[1]) {
                    return Err("duplicate library type target".into());
                }
            }
            LibraryTypePublication::Wasm { package_digest } => {
                check_digest(package_digest)?;
                if package_source.is_none() {
                    return Err("WASM library types require real Project provenance".into());
                }
            }
        }
        let source = Self {
            identity,
            contract_version,
            contract_digest,
            publication,
            package_source,
        };
        if source.retained_bytes() > MAX_LIBRARY_TYPE_SOURCE_BYTES {
            return Err("library type source byte budget exceeded".into());
        }
        Ok(Arc::new(source))
    }
    pub fn identity(&self) -> &LibraryIdentity {
        &self.identity
    }
    pub fn contract_version(&self) -> &str {
        &self.contract_version
    }
    pub fn contract_digest(&self) -> &str {
        &self.contract_digest
    }
    pub fn publication(&self) -> &LibraryTypePublication {
        &self.publication
    }
    pub fn package_source(&self) -> Option<LibraryPackageSource> {
        self.package_source
    }
    pub fn logical_bytes(&self) -> usize {
        self.identity.id.len()
            + self.identity.version.len()
            + self.contract_version.len()
            + self.contract_digest.len()
            + match &self.publication {
                LibraryTypePublication::Builtin { release, targets } => {
                    release.len() + targets.len() * std::mem::size_of::<LibraryTarget>()
                }
                LibraryTypePublication::Wasm { package_digest } => package_digest.len(),
            }
    }
    /// Owned source allocation and actual String/Vec capacities, charged once per Arc allocation.
    pub fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + 64
            + self.identity.id.capacity()
            + self.identity.version.capacity()
            + self.contract_version.capacity()
            + self.contract_digest.capacity()
            + match &self.publication {
                LibraryTypePublication::Builtin { release, targets } => {
                    release.capacity() + targets.capacity() * std::mem::size_of::<LibraryTarget>()
                }
                LibraryTypePublication::Wasm { package_digest } => package_digest.capacity(),
            }
    }
    fn provenance(&self) -> Option<(cell_id::CellId, cell_id::CellId, cell_id::CellId)> {
        self.package_source
            .map(|s| (s.project, s.asset, s.revision))
    }
}
fn check_digest(s: &String) -> Result<(), String> {
    if s.capacity() > 71
        || !s.strip_prefix("sha256:").is_some_and(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
    {
        return Err("library type source requires canonical sha256 digest".into());
    }
    Ok(())
}
impl Ord for LibraryTypeSource {
    fn cmp(&self, other: &Self) -> Ordering {
        (
            &self.identity.id,
            self.identity.namespace,
            &self.identity.version,
            &self.contract_version,
            &self.contract_digest,
            &self.publication,
            self.provenance(),
        )
            .cmp(&(
                &other.identity.id,
                other.identity.namespace,
                &other.identity.version,
                &other.contract_version,
                &other.contract_digest,
                &other.publication,
                other.provenance(),
            ))
    }
}
impl PartialOrd for LibraryTypeSource {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Hash for LibraryTypeSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (
            &self.identity.id,
            self.identity.namespace,
            &self.identity.version,
            &self.contract_version,
            &self.contract_digest,
            &self.publication,
            self.provenance(),
        )
            .hash(state);
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum TypeSource {
    Definition(DefinitionSourceKey),
    Library(Arc<LibraryTypeSource>),
}
impl TypeSource {
    pub fn definition(&self) -> Option<DefinitionSourceKey> {
        match self {
            Self::Definition(source) => Some(*source),
            _ => None,
        }
    }
    pub fn library(&self) -> Option<&Arc<LibraryTypeSource>> {
        match self {
            Self::Library(source) => Some(source),
            _ => None,
        }
    }
}
impl From<DefinitionSourceKey> for TypeSource {
    fn from(source: DefinitionSourceKey) -> Self {
        Self::Definition(source)
    }
}

/// Allocation-local physical accounting, never a nominal identity registry.
/// One table remains authoritative. Equal content in distinct allocations is
/// equal as a type source, but retains two actual source backings.
pub fn type_table_source_bytes(table: &TypeTable) -> Result<usize, String> {
    if table.len() > 64 {
        return Err("type table declaration budget exceeded".into());
    }
    let mut allocations = SourceAllocations::default();
    let mut bytes = 0usize;
    let mut include = |source: &TypeSource| -> Result<(), String> {
        if let TypeSource::Library(source) = source
            && allocations.insert(Arc::as_ptr(source) as usize)?
        {
            bytes = bytes
                .checked_add(source.retained_bytes())
                .ok_or("type source byte budget overflow")?;
            if bytes > 1024 * 1024 {
                return Err("type source allocation budget exceeded".into());
            }
        }
        Ok(())
    };
    for (key, declaration) in table {
        include(&key.source)?;
        match declaration {
            crate::CompiledTypeDeclaration::Array { element, .. } => {
                if let ValueType::Typed(key) = element {
                    include(&key.source)?;
                }
            }
            crate::CompiledTypeDeclaration::Struct { fields } => {
                if fields.len() > 256 {
                    return Err("struct declaration budget exceeded".into());
                }
                for field in fields.values() {
                    if let ValueType::Typed(key) = &field.data_type {
                        include(&key.source)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(bytes)
}

impl crate::CompiledProgram {
    /// Complete physical source backing retained by this frozen payload, including
    /// equal-source independent Arcs in pins/entries/defaults outside table keys.
    /// This method is an estimate, not authorization or a second type registry.
    pub fn type_source_bytes(&self) -> Result<usize, String> {
        let limits = blueprint_definition::DefinitionLimits::default();
        if self.types.len() > 64
            || self.graphs.len() > limits.graphs
            || self.entries.len() > limits.declarations
            || self.event_schemas.len() > limits.declarations
            || self.variables.len() > limits.declarations
            || self.locals.len() > limits.graphs
            || self.required_specs.len() > limits.declarations
            || self.public_signatures.len() > limits.declarations
            || self.import_signatures.len() > limits.declarations
        {
            return Err("type source outer structure budget exceeded".into());
        }
        if self.library_type_sources.len() > 64
            || self
                .public_signatures
                .values()
                .chain(self.import_signatures.values())
                .any(|s| s.library_type_sources.len() > 64)
            || self.required_library_calls.len() > 256
        {
            return Err("library source map budget exceeded".into());
        }
        let mut rows = 0usize;
        for declaration in self.types.values() {
            match declaration {
                crate::CompiledTypeDeclaration::Struct { fields } if fields.len() > 256 => {
                    return Err("struct declaration budget exceeded".into());
                }
                _ => {}
            }
        }
        for entry in self.entries.values() {
            scan_ports(entry.inputs.len(), &mut rows)?;
            scan_ports(entry.outputs.len(), &mut rows)?;
        }
        for ports in self.event_schemas.values() {
            scan_ports(ports.len(), &mut rows)?;
        }
        for locals in self.locals.values() {
            scan_ports(locals.len(), &mut rows)?;
        }
        for spec in &self.required_specs {
            scan_ports(spec.inputs.len(), &mut rows)?;
            scan_ports(spec.outputs.len(), &mut rows)?;
        }
        for signature in self
            .public_signatures
            .values()
            .chain(self.import_signatures.values())
        {
            scan_ports(signature.inputs.len(), &mut rows)?;
            scan_ports(signature.outputs.len(), &mut rows)?;
        }
        let mut allocations = SourceAllocations::default();
        let mut bytes = 0usize;
        let mut include = |key: &crate::TypeKey| -> Result<(), String> {
            if !self.types.contains_key(key) {
                return Err("program references unknown named type".into());
            }
            if let TypeSource::Library(source) = &key.source
                && allocations.insert(Arc::as_ptr(source) as usize)?
            {
                bytes = bytes
                    .checked_add(source.retained_bytes())
                    .ok_or("type source byte budget overflow")?;
                if bytes > 1024 * 1024 {
                    return Err("type source allocation budget exceeded".into());
                }
            }
            Ok(())
        };
        for (key, declaration) in &self.types {
            include(key)?;
            match declaration {
                crate::CompiledTypeDeclaration::Array { element, .. } => {
                    include_type(element, &mut include)?
                }
                crate::CompiledTypeDeclaration::Struct { fields } => {
                    for field in fields.values() {
                        include_type(&field.data_type, &mut include)?;
                    }
                }
                _ => {}
            }
        }
        let mut work = rows;
        for graph in self.graphs.values() {
            graph_sources(graph, 1, &mut work, &mut include)?;
        }
        for entry in self.entries.values() {
            for port in entry.inputs.iter().chain(&entry.outputs) {
                include_type(&port.ty, &mut include)?;
            }
        }
        for ports in self.event_schemas.values() {
            for port in ports {
                include_type(&port.ty, &mut include)?;
            }
        }
        for locals in self.locals.values() {
            for local in locals.values() {
                include_type(&local.data_type, &mut include)?;
                value_sources(&local.default, &mut work, &mut include)?;
            }
        }
        for (ty, value) in self.variables.values() {
            include_type(ty, &mut include)?;
            value_sources(value, &mut work, &mut include)?;
        }
        for spec in &self.required_specs {
            for port in spec.inputs.iter().chain(&spec.outputs) {
                include_type(&port.ty, &mut include)?;
            }
        }
        for signature in self
            .public_signatures
            .values()
            .chain(self.import_signatures.values())
        {
            for port in signature.inputs.iter().chain(&signature.outputs) {
                include_type(&port.ty, &mut include)?;
            }
        }
        drop(include);
        for source in self
            .library_type_sources
            .values()
            .chain(
                self.public_signatures
                    .values()
                    .flat_map(|s| s.library_type_sources.values()),
            )
            .chain(
                self.import_signatures
                    .values()
                    .flat_map(|s| s.library_type_sources.values()),
            )
            .chain(
                self.required_library_calls
                    .iter()
                    .filter_map(|call| call.type_source()),
            )
        {
            if allocations.insert(Arc::as_ptr(source) as usize)? {
                bytes = bytes
                    .checked_add(source.retained_bytes())
                    .filter(|n| *n <= 1024 * 1024)
                    .ok_or("type source allocation budget exceeded")?;
            }
        }
        Ok(bytes)
    }
}
fn include_type(
    ty: &ValueType,
    include: &mut impl FnMut(&crate::TypeKey) -> Result<(), String>,
) -> Result<(), String> {
    if let ValueType::Typed(key) = ty {
        include(key)?;
    }
    Ok(())
}
fn value_sources(
    value: &crate::Value,
    work: &mut usize,
    include: &mut impl FnMut(&crate::TypeKey) -> Result<(), String>,
) -> Result<(), String> {
    crate::visit_value(value, Default::default(), |value| {
        scan_work(1, work)?;
        match value {
            crate::Value::Array(value) => include(value.ty())?,
            crate::Value::Struct(value) => include(value.ty())?,
            crate::Value::Enum(value) => include(value.ty())?,
            _ => {}
        }
        Ok(())
    })?;
    Ok(())
}
fn graph_sources(
    graph: &crate::Graph,
    depth: usize,
    work: &mut usize,
    include: &mut impl FnMut(&crate::TypeKey) -> Result<(), String>,
) -> Result<(), String> {
    if depth > 64 {
        return Err("type source graph depth exceeded".into());
    }
    scan_work(graph.nodes.len(), work)?;
    use crate::NodeKind as N;
    for node in graph.nodes.values() {
        scan_work(
            node.input_types
                .len()
                .checked_add(node.output_types.len())
                .ok_or("type source traversal budget overflow")?,
            work,
        )?;
        for ty in node.input_types.values().chain(node.output_types.values()) {
            include_type(ty, include)?;
        }
        match &node.kind {
            N::ArrayMake { ty, element, .. }
            | N::ArrayGet { ty, element }
            | N::ArraySet { ty, element } => {
                include(ty)?;
                include_type(element, include)?;
            }
            N::StructMake { ty, fields } => {
                scan_ports(fields.len(), work)?;
                include(ty)?;
                for ty in fields.values() {
                    include_type(ty, include)?;
                }
            }
            N::StructGet { ty, field_type, .. } | N::StructSet { ty, field_type, .. } => {
                include(ty)?;
                include_type(field_type, include)?;
            }
            N::EnumConst { ty, .. } | N::EnumIs { ty, .. } | N::ForEach { ty, .. } => include(ty)?,
            N::GetLocal { ty, .. }
            | N::SetLocal { ty, .. }
            | N::Input { ty, .. }
            | N::Cast { ty }
            | N::GetVariable { ty, .. }
            | N::SetVariable { ty, .. }
            | N::GetBinding { ty, .. }
            | N::GetPublicProperty { ty, .. }
            | N::Event { ty, .. }
            | N::AsyncWait { ty, .. } => include_type(ty, include)?,
            N::Output { expected, .. } => include_type(expected, include)?,
            N::HostQuery {
                inputs, outputs, ..
            }
            | N::HostCommand {
                inputs, outputs, ..
            }
            | N::HostTask {
                inputs, outputs, ..
            }
            | N::CallFunction {
                inputs, outputs, ..
            }
            | N::CallTask {
                inputs, outputs, ..
            }
            | N::PublicCall {
                inputs, outputs, ..
            } => {
                scan_ports(inputs.len(), work)?;
                scan_ports(outputs.len(), work)?;
                for ty in inputs.values().chain(outputs.values()) {
                    include_type(ty, include)?;
                }
            }
            N::EmitEvent { inputs, .. } => {
                scan_ports(inputs.len(), work)?;
                for ty in inputs.values() {
                    include_type(ty, include)?;
                }
            }
            N::WaitEvent { outputs, .. } | N::Return { outputs } => {
                scan_ports(outputs.len(), work)?;
                for ty in outputs.values() {
                    include_type(ty, include)?;
                }
            }
            N::Const { value } => value_sources(value, work, include)?,
            N::SubGraph {
                graph, output_ty, ..
            } => {
                include_type(output_ty, include)?;
                graph_sources(graph, depth + 1, work, include)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn scan_work(count: usize, work: &mut usize) -> Result<(), String> {
    *work = work
        .checked_add(count)
        .filter(|work| *work <= 262144)
        .ok_or("type source traversal budget exceeded")?;
    Ok(())
}
fn scan_ports(count: usize, work: &mut usize) -> Result<(), String> {
    if count > 256 {
        return Err("type source member budget exceeded".into());
    }
    scan_work(count, work)
}

/// Pure bounded projection. Source metadata is not a Runtime authorization proof.
/// Hash/release verification belongs to the caller's frozen catalog.
pub fn compile_library_type_table(
    source: &Arc<LibraryTypeSource>,
    declarations: &[blueprint_definition::TypeDeclaration],
) -> Result<TypeTable, String> {
    use blueprint_definition::{PinType as P, TypeDeclarationKind as D};
    blueprint_definition::validate_type_table(declarations, Default::default())
        .map_err(|error| error.to_string())?;
    let ty = |pin| -> Result<ValueType, String> {
        match pin {
            P::NamedType(id) => Ok(ValueType::Typed(crate::TypeKey {
                source: TypeSource::Library(source.clone()),
                id,
            })),
            P::Integer => Ok(ValueType::Int),
            P::Number => Ok(ValueType::Float),
            P::Boolean => Ok(ValueType::Bool),
            P::String => Ok(ValueType::Str),
            P::Text => Ok(ValueType::Text),
            P::Color => Ok(ValueType::Color),
            P::Name => Ok(ValueType::Name),
            P::Vector => Ok(ValueType::Vector),
            _ => Err(
                "library closure requires same-source named types and persistent scalar leaves"
                    .into(),
            ),
        }
    };
    let mut table = TypeTable::new();
    for declaration in declarations {
        let key = crate::TypeKey {
            source: TypeSource::Library(source.clone()),
            id: declaration.id,
        };
        let body = match &declaration.body {
            D::Array {
                element,
                max_items,
                element_numeric,
            } => crate::CompiledTypeDeclaration::Array {
                element_numeric: element_numeric.clone(),
                element: ty(*element)?,
                max_items: *max_items,
            },
            D::Struct { fields } => crate::CompiledTypeDeclaration::Struct {
                fields: fields
                    .iter()
                    .map(|field| {
                        Ok((
                            field.id,
                            crate::CompiledStructField {
                                numeric: field.numeric.clone(),
                                name: field.name.clone(),
                                data_type: ty(field.data_type)?,
                            },
                        ))
                    })
                    .collect::<Result<_, String>>()?,
            },
            D::Enum { variants } => crate::CompiledTypeDeclaration::Enum {
                variants: variants
                    .iter()
                    .map(|variant| (variant.id, variant.name.clone()))
                    .collect(),
            },
        };
        table.insert(key, body);
    }
    crate::validate_type_table(&table)?;
    Ok(table)
}

/// Conservative retained raw declaration cost; Source Arc backing is deliberately
/// separate. Call before cloning an instance/public signature snapshot.
pub fn public_signature_retained_bytes(
    signature: &blueprint_definition::PublicInterfaceSignature,
) -> Result<usize, String> {
    if signature.inputs.len() > 256
        || signature.outputs.len() > 256
        || signature.required_types.len() > 64
        || signature.required_import_types.len() > 64
        || signature.required_library_types.len() > 64
    {
        return Err("public signature shape budget exceeded".into());
    }
    let mut bytes = std::mem::size_of_val(signature) + 128;
    let mut add = |n: usize| -> Result<(), String> {
        bytes = bytes
            .checked_add(n)
            .filter(|n| *n <= 16 * 1024 * 1024)
            .ok_or("public signature retained budget exceeded")?;
        Ok(())
    };
    add(signature
        .inputs
        .capacity()
        .checked_add(signature.outputs.capacity())
        .and_then(|n| n.checked_mul(std::mem::size_of::<blueprint_definition::PortDeclaration>()))
        .ok_or("public port capacity overflow")?)?;
    add(signature
        .required_import_types
        .capacity()
        .checked_mul(std::mem::size_of::<
            blueprint_definition::ImportedTypeContract,
        >())
        .ok_or("public import capacity overflow")?)?;
    add(signature
        .required_library_types
        .capacity()
        .checked_mul(std::mem::size_of::<blueprint_definition::LibraryImport>())
        .ok_or("public library capacity overflow")?)?;
    for port in signature.inputs.iter().chain(&signature.outputs) {
        add(std::mem::size_of_val(port) + 128 + port.name.capacity())?;
    }
    add(signature
        .required_types
        .capacity()
        .checked_mul(std::mem::size_of::<blueprint_definition::TypeDeclaration>())
        .ok_or("public types capacity overflow")?)?;
    for contract in &signature.required_import_types {
        add(contract
            .types
            .capacity()
            .checked_mul(std::mem::size_of::<blueprint_definition::TypeDeclaration>())
            .ok_or("public imported types capacity overflow")?)?;
    }
    for declarations in std::iter::once(signature.required_types.as_slice()).chain(
        signature
            .required_import_types
            .iter()
            .map(|c| c.types.as_slice()),
    ) {
        add(raw_type_bytes(declarations)?)?;
    }
    for import in &signature.required_library_types {
        let lib = &import.library;
        add(std::mem::size_of_val(import)
            + 128
            + lib.id.capacity()
            + lib.version.capacity()
            + lib.name.capacity()
            + lib.description.capacity()
            + lib.schema_id.capacity())?;
        add(lib
            .types
            .capacity()
            .checked_mul(std::mem::size_of::<blueprint_definition::TypeDeclaration>())
            .ok_or("public library types capacity overflow")?)?;
        add(raw_type_bytes(&lib.types)?)?;
        if lib.functions.len() > 256 || import.callables.len() > 256 {
            return Err("public callable budget exceeded".into());
        }
        add(lib
            .functions
            .capacity()
            .checked_mul(std::mem::size_of::<
                blueprint_definition::function_library::CallableSpec,
            >())
            .ok_or("public callable capacity overflow")?)?;
        add(import
            .callables
            .capacity()
            .checked_mul(std::mem::size_of::<
                blueprint_definition::function_library::ExactCallableRef,
            >())
            .ok_or("public exact ref capacity overflow")?)?;
        for function in &lib.functions {
            add(std::mem::size_of_val(function)
                + 128
                + function.id.capacity()
                + function.version.capacity()
                + function.name.capacity()
                + function.category.capacity()
                + function.description.capacity())?;
            if function.inputs.len() > 256
                || function.outputs.len() > 256
                || function.parameters.len() > 256
                || function.errors.len() > 256
                || function.capabilities.len() > 256
            {
                return Err("public field budget exceeded".into());
            }
            add(function
                .inputs
                .capacity()
                .checked_add(function.outputs.capacity())
                .and_then(|n| {
                    n.checked_mul(std::mem::size_of::<
                        blueprint_definition::function_library::CallablePortSpec,
                    >())
                })
                .ok_or("public field capacity overflow")?)?;
            add(function
                .parameters
                .capacity()
                .checked_mul(std::mem::size_of::<
                    blueprint_definition::function_library::CallableParameterSpec,
                >())
                .ok_or("public param capacity overflow")?)?;
            add(function
                .errors
                .capacity()
                .checked_mul(std::mem::size_of::<
                    blueprint_definition::function_library::CallableErrorSpec,
                >())
                .ok_or("public errors capacity overflow")?)?;
            add(function
                .capabilities
                .capacity()
                .checked_mul(std::mem::size_of::<String>())
                .ok_or("public caps capacity overflow")?)?;
            for p in function.inputs.iter().chain(&function.outputs) {
                add(std::mem::size_of_val(p)
                    + 128
                    + p.key.capacity()
                    + p.name.capacity()
                    + p.default.as_ref().map_or(0, |v| {
                        if let blueprint_definition::function_library::ScalarValue::String(s) = v {
                            s.capacity()
                        } else {
                            0
                        }
                    }))?;
            }
            for p in &function.parameters {
                add(std::mem::size_of_val(p)
                    + 128
                    + p.key.capacity()
                    + p.name.capacity()
                    + p.default.as_ref().map_or(0, |v| {
                        if let blueprint_definition::function_library::ScalarValue::String(s) = v {
                            s.capacity()
                        } else {
                            0
                        }
                    }))?;
            }
            for c in &function.capabilities {
                add(c.capacity() + std::mem::size_of::<String>() + 64)?;
            }
            for e in &function.errors {
                add(std::mem::size_of_val(e)
                    + 128
                    + e.code.capacity()
                    + e.name.capacity()
                    + e.description.capacity())?;
            }
        }
        for reference in &import.callables {
            let i = &reference.identity;
            add(std::mem::size_of_val(reference)
                + 128
                + i.library.id.capacity()
                + i.library.version.capacity()
                + i.function_id.capacity()
                + i.contract_version.capacity()
                + i.contract_digest.capacity())?;
            use blueprint_definition::function_library::ImplementationRef as I;
            match &reference.implementation {
                I::Builtin {
                    implementation_release,
                    targets,
                } => add(implementation_release.capacity()
                    + targets.capacity()
                        * std::mem::size_of::<
                            blueprint_definition::function_library::LibraryTarget,
                        >())?,
                I::Wasm {
                    package_digest,
                    module_digest,
                    profile,
                    ..
                } => {
                    add(package_digest.capacity() + module_digest.capacity() + profile.capacity())?
                }
            }
        }
    }
    Ok(bytes)
}
fn raw_type_bytes(types: &[blueprint_definition::TypeDeclaration]) -> Result<usize, String> {
    if types.len() > 64 {
        return Err("public type declaration budget exceeded".into());
    }
    let mut bytes = 0usize;
    for ty in types {
        bytes = bytes
            .checked_add(std::mem::size_of_val(ty) + 128 + ty.name.capacity())
            .ok_or("public type cost overflow")?;
        match &ty.body {
            blueprint_definition::TypeDeclarationKind::Array { .. } => {}
            blueprint_definition::TypeDeclarationKind::Struct { fields } => {
                if fields.len() > 256 {
                    return Err("public field budget exceeded".into());
                }
                bytes = bytes
                    .checked_add(
                        fields
                            .capacity()
                            .checked_mul(std::mem::size_of::<
                                blueprint_definition::StructFieldDeclaration,
                            >())
                            .ok_or("public field capacity overflow")?,
                    )
                    .ok_or("public type capacity overflow")?;
                for f in fields {
                    bytes = bytes
                        .checked_add(std::mem::size_of_val(f) + 128 + f.name.capacity())
                        .ok_or("public field cost overflow")?;
                }
            }
            blueprint_definition::TypeDeclarationKind::Enum { variants } => {
                if variants.len() > 256 {
                    return Err("public variant budget exceeded".into());
                }
                bytes = bytes
                    .checked_add(
                        variants
                            .capacity()
                            .checked_mul(std::mem::size_of::<
                                blueprint_definition::EnumVariantDeclaration,
                            >())
                            .ok_or("public variant capacity overflow")?,
                    )
                    .ok_or("public type capacity overflow")?;
                for v in variants {
                    bytes = bytes
                        .checked_add(std::mem::size_of_val(v) + 128 + v.name.capacity())
                        .ok_or("public variant cost overflow")?;
                }
            }
        }
    }
    Ok(bytes)
}
