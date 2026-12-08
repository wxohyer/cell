//! 增量适配器签名度量门面：定义签名缓存记账、宿主签名源与定位器类型，并拆分核心度量、查找实现与单元测试子模块。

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
    pub(super) catalog: Arc<[blueprint::HostOperationSpec]>,
    signatures: Vec<HostSignature>,
    operations: BTreeMap<(blueprint_definition::HostOperation, u32), usize>,
}
impl ResolvedHostSignatures {
    #[cfg(test)]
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
            catalog,
            signatures,
            operations,
        }))
    }
    #[cfg(test)]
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
    library_creation: Option<node_budget::LibraryCreationMetrics>,
    library_source_native: u64,
}

#[path = "signature_metrics/lookup_impls.rs"]
mod lookup_impls;
#[path = "signature_metrics/metrics_impl.rs"]
mod metrics_impl;

pub(super) use lookup_impls::choice_native_unit;
use lookup_impls::selection_source_upper;

#[cfg(test)]
#[path = "signature_metrics/tests.rs"]
mod tests;
