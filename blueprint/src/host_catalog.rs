//! Immutable borrowed Host declarations and structural preparation accounting.
//!
//! A source must call `before_operation` before reading/emitting each operation.
//! Measuring and materializing use the caller's existing preparation reservation;
//! neither creates a quota nor grants authority to a runtime implementation.
use crate::{
    DefinitionSourceKey, HostOperation, HostOperationKind, HostOperationSpec, HostParameter,
    LibraryTypePublication, LibraryTypeSource, ObjectKind, TypeKey, TypeSource, ValueType,
};
use blueprint_definition::{
    LibraryPackageSource, TypeId,
    function_library::{LibraryIdentity, LibraryTarget},
};
use cell_id::CellId;
use std::mem::size_of;

mod builtin;
pub use builtin::BuiltinHostCatalog;

/// The provider owns namespace/generation and must invalidate it when declarations
/// change. Schema/rules bind the interpretation, independently of author revisions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostCatalogIdentity<'a> {
    pub namespace: &'a str,
    pub generation: u64,
    pub schema: u32,
    pub rules: u32,
}

pub trait HostCatalogSource {
    fn identity(&self) -> HostCatalogIdentity<'_>;
    fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), String>;
}
pub trait HostCatalogVisitor {
    /// Called before the provider accesses an operation's metadata. A rejection
    /// stops enumeration before that operation's view or owning value is built.
    fn before_operation(&mut self) -> Result<(), String>;
    fn operation(&mut self, operation: HostOperationView<'_>) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug)]
pub struct HostCatalogView<'a> {
    pub identity: HostCatalogIdentity<'a>,
    pub specs: &'a [HostOperationSpec],
}
impl HostCatalogSource for HostCatalogView<'_> {
    fn identity(&self) -> HostCatalogIdentity<'_> {
        self.identity
    }
    fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), String> {
        for spec in self.specs {
            sink.before_operation()?;
            sink.operation(HostOperationView {
                operation: spec.operation,
                version: spec.version,
                kind: spec.kind,
                inputs: HostParametersView::Existing(&spec.inputs),
                outputs: HostParametersView::Existing(&spec.outputs),
            })?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HostOperationView<'a> {
    pub operation: HostOperation,
    pub version: u32,
    pub kind: HostOperationKind,
    pub inputs: HostParametersView<'a>,
    pub outputs: HostParametersView<'a>,
}
#[derive(Clone, Copy, Debug)]
pub enum HostParametersView<'a> {
    Existing(&'a [HostParameter]),
    Declared(&'a [HostParameterView<'a>]),
}
impl<'a> HostParametersView<'a> {
    pub fn len(self) -> usize {
        match self {
            Self::Existing(ports) => ports.len(),
            Self::Declared(ports) => ports.len(),
        }
    }
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
    pub fn get(self, index: usize) -> Option<HostParameterView<'a>> {
        match self {
            Self::Declared(ports) => ports.get(index).copied(),
            Self::Existing(ports) => ports.get(index).map(|port| HostParameterView {
                name: &port.name,
                ty: HostValueTypeView::Existing(&port.ty),
                object_kind: port.object_kind,
            }),
        }
    }
    pub fn iter(self) -> impl ExactSizeIterator<Item = HostParameterView<'a>> {
        (0..self.len()).map(move |index| self.get(index).expect("port slice index"))
    }
}
#[derive(Clone, Copy, Debug)]
pub struct HostParameterView<'a> {
    pub name: &'a str,
    pub ty: HostValueTypeView<'a>,
    pub object_kind: Option<ObjectKind>,
}
#[derive(Clone, Copy, Debug)]
pub enum HostValueTypeView<'a> {
    Existing(&'a ValueType),
    DeclaredTyped {
        source: TypeSourceView<'a>,
        id: TypeId,
    },
}
impl<'a> HostValueTypeView<'a> {
    pub fn type_source(self) -> Option<TypeSourceView<'a>> {
        match self {
            Self::Existing(ValueType::Typed(key)) => Some(TypeSourceView::from(&key.source)),
            Self::DeclaredTyped { source, .. } => Some(source),
            _ => None,
        }
    }
    pub fn type_id(self) -> Option<TypeId> {
        match self {
            Self::Existing(ValueType::Typed(key)) => Some(key.id),
            Self::DeclaredTyped { id, .. } => Some(id),
            _ => None,
        }
    }
    fn materialize(self) -> Result<ValueType, String> {
        match self {
            Self::Existing(ty) => Ok(ty.clone()),
            Self::DeclaredTyped { source, id } => Ok(ValueType::Typed(TypeKey {
                source: source.materialize()?,
                id,
            })),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypeSourceView<'a> {
    Definition(DefinitionSourceKey),
    Library(LibraryTypeSourceView<'a>),
}
impl<'a> From<&'a TypeSource> for TypeSourceView<'a> {
    fn from(source: &'a TypeSource) -> Self {
        match source {
            TypeSource::Definition(source) => Self::Definition(*source),
            TypeSource::Library(source) => {
                Self::Library(LibraryTypeSourceView::from(source.as_ref()))
            }
        }
    }
}
impl TypeSourceView<'_> {
    fn materialize(self) -> Result<TypeSource, String> {
        Ok(match self {
            Self::Definition(source) => TypeSource::Definition(source),
            Self::Library(source) => TypeSource::Library(LibraryTypeSource::new(
                LibraryIdentity {
                    id: source.id.into(),
                    namespace: source.namespace,
                    version: source.version.into(),
                },
                source.contract_version.into(),
                source.contract_digest.into(),
                match source.publication {
                    LibraryTypePublicationView::Builtin { release, targets } => {
                        LibraryTypePublication::Builtin {
                            release: release.into(),
                            targets: targets.to_vec(),
                        }
                    }
                    LibraryTypePublicationView::Wasm { package_digest } => {
                        LibraryTypePublication::Wasm {
                            package_digest: package_digest.into(),
                        }
                    }
                },
                source.package_source,
            )?),
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LibraryTypeSourceView<'a> {
    pub id: &'a str,
    pub namespace: CellId,
    pub version: &'a str,
    pub contract_version: &'a str,
    pub contract_digest: &'a str,
    pub publication: LibraryTypePublicationView<'a>,
    pub package_source: Option<LibraryPackageSource>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryTypePublicationView<'a> {
    Builtin {
        release: &'a str,
        targets: &'a [LibraryTarget],
    },
    Wasm {
        package_digest: &'a str,
    },
}
impl<'a> From<&'a LibraryTypeSource> for LibraryTypeSourceView<'a> {
    fn from(source: &'a LibraryTypeSource) -> Self {
        Self {
            id: &source.identity().id,
            namespace: source.identity().namespace,
            version: &source.identity().version,
            contract_version: source.contract_version(),
            contract_digest: source.contract_digest(),
            publication: match source.publication() {
                LibraryTypePublication::Builtin { release, targets } => {
                    LibraryTypePublicationView::Builtin { release, targets }
                }
                LibraryTypePublication::Wasm { package_digest } => {
                    LibraryTypePublicationView::Wasm { package_digest }
                }
            },
            package_source: source.package_source(),
        }
    }
}

/// A reservation request passed directly to the existing opening budget. Work
/// includes metadata visits and constructor validation; bytes precede allocations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CatalogPreparationCost {
    pub work_units: u64,
    pub staged_bytes: u64,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ActualCatalogMetrics {
    pub operations: u64,
    pub ports: u64,
    pub port_lists: u64,
    pub max_ports_per_operation: u64,
    pub max_ports_per_list: u64,
    pub port_name_bytes: u64,
    pub max_port_name_bytes: u64,
    pub operation_identifier_bytes: u64,
    pub object_kind_ports: u64,
    pub type_source_occurrences: u64,
    pub library_source_occurrences: u64,
    pub source_string_count: u64,
    pub source_string_bytes: u64,
    pub source_targets: u64,
    /// Construction cost for declared sources, excluding reused Arc leases.
    pub new_source_bytes: u64,
    /// Reachable source backing, including existing Arc leases. Per occurrence
    /// upper bounds deliberately take no unproved sharing credit.
    pub retained_source_bytes: u64,
    /// Paid identity access/comparison work for a complete source visit.
    pub identity_work: u64,
    pub constructor_work: u64,
}
fn add(left: u64, right: u64) -> Result<u64, String> {
    left.checked_add(right)
        .ok_or_else(|| "Host catalog accounting overflow".into())
}
fn mul(left: u64, right: u64) -> Result<u64, String> {
    left.checked_mul(right)
        .ok_or_else(|| "Host catalog accounting overflow".into())
}
fn string_bytes(bytes: u64, count: u64) -> Result<u64, String> {
    add(mul(bytes, 2)?, mul(count, 32)?)
}
impl ActualCatalogMetrics {
    pub fn owned_specs_upper_bound(self) -> Result<u64, String> {
        add(
            add(
                add(
                    mul(self.operations, size_of::<HostOperationSpec>() as u64)?,
                    mul(self.ports, size_of::<HostParameter>() as u64)?,
                )?,
                string_bytes(self.port_name_bytes, self.ports)?,
            )?,
            add(mul(add(self.port_lists, 1)?, 64)?, self.new_source_bytes)?,
        )
    }
    pub fn retained_specs_upper_bound(self) -> Result<u64, String> {
        add(
            self.owned_specs_upper_bound()? - self.new_source_bytes,
            self.retained_source_bytes,
        )
    }
    pub fn metadata_work(self) -> Result<u64, String> {
        add(
            self.identity_work,
            add(
                self.operations,
                add(self.ports, self.type_source_occurrences)?,
            )?,
        )
    }
    pub fn checked_add(self, rhs: Self) -> Result<Self, String> {
        macro_rules! combine { ($($field:ident),*) => { Ok(Self {
            $($field: add(self.$field, rhs.$field)?,)*
            max_ports_per_operation: self.max_ports_per_operation.max(rhs.max_ports_per_operation),
            max_ports_per_list: self.max_ports_per_list.max(rhs.max_ports_per_list),
            max_port_name_bytes: self.max_port_name_bytes.max(rhs.max_port_name_bytes),
        }) }; }
        combine!(
            operations,
            ports,
            port_lists,
            port_name_bytes,
            operation_identifier_bytes,
            object_kind_ports,
            type_source_occurrences,
            library_source_occurrences,
            source_string_count,
            source_string_bytes,
            source_targets,
            new_source_bytes,
            retained_source_bytes,
            identity_work,
            constructor_work
        )
    }
}
fn operation_metrics(
    spec: HostOperationView<'_>,
    reserve: &mut impl FnMut(CatalogPreparationCost) -> Result<(), String>,
) -> Result<ActualCatalogMetrics, String> {
    let mut metrics = ActualCatalogMetrics {
        operations: 1,
        port_lists: 2,
        operation_identifier_bytes: spec.operation.identifier().len() as u64,
        max_ports_per_operation: add(spec.inputs.len() as u64, spec.outputs.len() as u64)?,
        max_ports_per_list: spec.inputs.len().max(spec.outputs.len()) as u64,
        ..Default::default()
    };
    for ports in [spec.inputs, spec.outputs] {
        for index in 0..ports.len() {
            reserve(CatalogPreparationCost {
                work_units: 1,
                staged_bytes: 0,
            })?;
            let port = ports.get(index).expect("port slice index");
            metrics.ports = add(metrics.ports, 1)?;
            metrics.port_name_bytes = add(metrics.port_name_bytes, port.name.len() as u64)?;
            metrics.max_port_name_bytes = metrics.max_port_name_bytes.max(port.name.len() as u64);
            metrics.object_kind_ports = add(
                metrics.object_kind_ports,
                u64::from(port.object_kind.is_some()),
            )?;
            if matches!(
                port.ty,
                HostValueTypeView::Existing(ValueType::Typed(_))
                    | HostValueTypeView::DeclaredTyped { .. }
            ) {
                reserve(CatalogPreparationCost {
                    work_units: 1,
                    staged_bytes: 0,
                })?;
                let source = port.ty.type_source().expect("nominal source");
                metrics.type_source_occurrences = add(metrics.type_source_occurrences, 1)?;
                if let TypeSourceView::Library(source) = source {
                    metrics.library_source_occurrences =
                        add(metrics.library_source_occurrences, 1)?;
                    let mut bytes = 0;
                    for text in [
                        source.id,
                        source.version,
                        source.contract_version,
                        source.contract_digest,
                    ] {
                        bytes = add(bytes, text.len() as u64)?;
                    }
                    let (text, targets) = match source.publication {
                        LibraryTypePublicationView::Builtin { release, targets } => {
                            (release, targets.len() as u64)
                        }
                        LibraryTypePublicationView::Wasm { package_digest } => (package_digest, 0),
                    };
                    bytes = add(bytes, text.len() as u64)?;
                    metrics.source_string_count = add(metrics.source_string_count, 5)?;
                    metrics.source_string_bytes = add(metrics.source_string_bytes, bytes)?;
                    metrics.source_targets = add(metrics.source_targets, targets)?;
                    let allocation = add(
                        size_of::<LibraryTypeSource>() as u64 + 128,
                        add(
                            string_bytes(bytes, 5)?,
                            mul(targets, size_of::<LibraryTarget>() as u64)?,
                        )?,
                    )?;
                    let retained = match port.ty {
                        HostValueTypeView::Existing(ValueType::Typed(TypeKey {
                            source: TypeSource::Library(existing),
                            ..
                        })) => existing.retained_bytes() as u64,
                        _ => allocation,
                    };
                    metrics.retained_source_bytes = add(metrics.retained_source_bytes, retained)?;
                    if matches!(port.ty, HostValueTypeView::DeclaredTyped { .. }) {
                        metrics.new_source_bytes = add(metrics.new_source_bytes, allocation)?;
                        metrics.constructor_work =
                            add(metrics.constructor_work, add(mul(bytes, 4)?, targets)?)?;
                    }
                }
            }
        }
    }
    metrics.constructor_work = add(metrics.constructor_work, metrics.port_name_bytes)?;
    Ok(metrics)
}

/// Enforces the provider's reservation protocol and immutable catalog identity.
/// It wraps arbitrary providers as well as builtins, so omission of a preflight
/// call cannot turn an untrusted implementation into an unmetered path.
struct CheckedCatalogVisitor<'a> {
    sink: &'a mut dyn HostCatalogVisitor,
    armed: bool,
}
impl HostCatalogVisitor for CheckedCatalogVisitor<'_> {
    fn before_operation(&mut self) -> Result<(), String> {
        if self.armed {
            return Err("Host catalog emitted duplicate operation preflight".into());
        }
        self.sink.before_operation()?;
        self.armed = true;
        Ok(())
    }
    fn operation(&mut self, operation: HostOperationView<'_>) -> Result<(), String> {
        if !std::mem::replace(&mut self.armed, false) {
            return Err("Host catalog operation was not prepaid".into());
        }
        self.sink.operation(operation)
    }
}
fn visit_checked(
    source: &dyn HostCatalogSource,
    sink: &mut dyn HostCatalogVisitor,
) -> Result<(), String> {
    let mut checked = CheckedCatalogVisitor { sink, armed: false };
    source.visit(&mut checked)?;
    if checked.armed {
        return Err("Host catalog operation preflight has no operation".into());
    }
    Ok(())
}
fn identity_before<'a>(
    source: &'a dyn HostCatalogSource,
    reserve: &mut impl FnMut(CatalogPreparationCost) -> Result<(), String>,
) -> Result<HostCatalogIdentity<'a>, String> {
    reserve(CatalogPreparationCost {
        work_units: 1,
        staged_bytes: 0,
    })?;
    Ok(source.identity())
}
fn identity_after(
    source: &dyn HostCatalogSource,
    before: HostCatalogIdentity<'_>,
    reserve: &mut impl FnMut(CatalogPreparationCost) -> Result<(), String>,
) -> Result<u64, String> {
    reserve(CatalogPreparationCost {
        work_units: 1,
        staged_bytes: 0,
    })?;
    let after = source.identity();
    let compare = add(before.namespace.len() as u64, after.namespace.len() as u64)?;
    reserve(CatalogPreparationCost {
        work_units: compare,
        staged_bytes: 0,
    })?;
    if before != after {
        return Err("Host catalog identity changed during preparation".into());
    }
    add(2, compare)
}

pub fn measure_host_catalog(
    source: &dyn HostCatalogSource,
    mut reserve: impl FnMut(CatalogPreparationCost) -> Result<(), String>,
) -> Result<ActualCatalogMetrics, String> {
    struct Measure<'a, F> {
        metrics: ActualCatalogMetrics,
        reserve: &'a mut F,
    }
    impl<F: FnMut(CatalogPreparationCost) -> Result<(), String>> HostCatalogVisitor for Measure<'_, F> {
        fn before_operation(&mut self) -> Result<(), String> {
            (self.reserve)(CatalogPreparationCost {
                work_units: 1,
                staged_bytes: 0,
            })
        }
        fn operation(&mut self, spec: HostOperationView<'_>) -> Result<(), String> {
            self.metrics = self
                .metrics
                .checked_add(operation_metrics(spec, self.reserve)?)?;
            Ok(())
        }
    }
    let before = identity_before(source, &mut reserve)?;
    let mut visitor = Measure {
        metrics: ActualCatalogMetrics::default(),
        reserve: &mut reserve,
    };
    visit_checked(source, &mut visitor)?;
    let mut metrics = visitor.metrics;
    metrics.identity_work = identity_after(source, before, &mut reserve)?;
    Ok(metrics)
}

/// Materializes incrementally: each operation, all ports, and every newly owned
/// source are reserved before the corresponding Vec/String/Arc construction.
/// Repeated enumeration or process-global warmness is never an allocation waiver.
pub fn materialize_host_catalog(
    source: &dyn HostCatalogSource,
    mut reserve: impl FnMut(CatalogPreparationCost) -> Result<(), String>,
) -> Result<Vec<HostOperationSpec>, String> {
    struct Build<'a, F> {
        specs: Vec<HostOperationSpec>,
        reserve: &'a mut F,
    }
    impl<F: FnMut(CatalogPreparationCost) -> Result<(), String>> HostCatalogVisitor for Build<'_, F> {
        fn before_operation(&mut self) -> Result<(), String> {
            (self.reserve)(CatalogPreparationCost {
                work_units: 1,
                staged_bytes: 0,
            })
        }
        fn operation(&mut self, spec: HostOperationView<'_>) -> Result<(), String> {
            let metrics = operation_metrics(spec, self.reserve)?;
            // try_reserve_exact may move the complete existing prefix; reserve
            // that real growth before touching the result vector as well.
            let growth = mul(
                add(self.specs.len() as u64, 1)?,
                size_of::<HostOperationSpec>() as u64,
            )?;
            (self.reserve)(CatalogPreparationCost {
                work_units: add(metrics.constructor_work, growth)?,
                staged_bytes: add(metrics.owned_specs_upper_bound()?, add(growth, 64)?)?,
            })?;
            self.specs
                .try_reserve_exact(1)
                .map_err(|_| "Host catalog allocation failed".to_string())?;
            let ports = |ports: HostParametersView<'_>| -> Result<Vec<HostParameter>, String> {
                let mut output = Vec::new();
                output
                    .try_reserve_exact(ports.len())
                    .map_err(|_| "Host port allocation failed".to_string())?;
                for port in ports.iter() {
                    output.push(HostParameter {
                        name: port.name.into(),
                        ty: port.ty.materialize()?,
                        object_kind: port.object_kind,
                    });
                }
                Ok(output)
            };
            self.specs.push(HostOperationSpec {
                operation: spec.operation,
                version: spec.version,
                kind: spec.kind,
                inputs: ports(spec.inputs)?,
                outputs: ports(spec.outputs)?,
            });
            Ok(())
        }
    }
    let before = identity_before(source, &mut reserve)?;
    let mut visitor = Build {
        specs: Vec::new(),
        reserve: &mut reserve,
    };
    visit_checked(source, &mut visitor)?;
    let specs = visitor.specs;
    identity_after(source, before, &mut reserve)?;
    Ok(specs)
}

#[cfg(test)]
mod tests;

/// Preserves the caller's reservation error without adding a Project dependency.
/// Source/definition errors remain distinct from budget or other admission errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CatalogBuildError<E> {
    Reservation(E),
    Source(String),
}
fn preserve_reservation_error<T, E>(
    mut reserve: impl FnMut(CatalogPreparationCost) -> Result<(), E>,
    operation: impl FnOnce(
        &mut dyn FnMut(CatalogPreparationCost) -> Result<(), String>,
    ) -> Result<T, String>,
) -> Result<T, CatalogBuildError<E>> {
    let mut original = None;
    let result = operation(&mut |cost| {
        // A misbehaving source cannot swallow a rejected reservation and then
        // resume building through a later successful callback.
        if original.is_some() {
            return Err("Host catalog reservation rejected".into());
        }
        reserve(cost).map_err(|error| {
            original = Some(error);
            "Host catalog reservation rejected".to_string()
        })
    });
    match original {
        Some(error) => Err(CatalogBuildError::Reservation(error)),
        None => result.map_err(CatalogBuildError::Source),
    }
}
/// Formal preparation entry preserving the original caller error type.
pub fn try_measure_host_catalog<E>(
    source: &dyn HostCatalogSource,
    reserve: impl FnMut(CatalogPreparationCost) -> Result<(), E>,
) -> Result<ActualCatalogMetrics, CatalogBuildError<E>> {
    preserve_reservation_error(reserve, |reserve| measure_host_catalog(source, reserve))
}
/// Formal owning preparation entry preserving the original caller error type.
pub fn try_materialize_host_catalog<E>(
    source: &dyn HostCatalogSource,
    reserve: impl FnMut(CatalogPreparationCost) -> Result<(), E>,
) -> Result<Vec<HostOperationSpec>, CatalogBuildError<E>> {
    preserve_reservation_error(reserve, |reserve| materialize_host_catalog(source, reserve))
}
