//! Numeric costs for resolving every actual nominal Host source. Profiles are
//! valid only beside the exact immutable catalog lease and library records from
//! which they were built; a changed record/source/schema/rules rebuilds them.
//! No library declaration or author value is retained in this projection.
use super::json_owning::JsonOwning;
use super::*;
use blueprint::{CatalogPreparationCost, HostOperationSpec, TypeSource, ValueType};

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::program_adapter::incremental) struct TypeResolutionMetrics {
    pub(super) work: u64,
    pub(super) stage: u64,
    pub(super) source_uses: u64,
    pub(super) library_records: u64,
    pub(super) shape_visit_work: u64,
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("type resolution cost addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("type resolution cost multiplication overflow"))
}
fn levels(n: u64) -> u64 {
    u64::from(u64::BITS - n.max(1).leading_zeros())
}
impl TypeResolutionMetrics {
    pub(super) fn merge(&mut self, fee: Self) -> Result<(), ProjectCommandError> {
        self.work = add(self.work, fee.work)?;
        self.stage = self.stage.max(fee.stage);
        self.source_uses = add(self.source_uses, fee.source_uses)?;
        self.library_records = add(self.library_records, fee.library_records)?;
        self.shape_visit_work = add(self.shape_visit_work, fee.shape_visit_work)?;
        Ok(())
    }
    /// signatures() and host_signatures_using() both resolve ports; the caller
    /// supplies the current algorithm's conversion count, independently of types.
    pub(super) fn scans(self, conversions: u64) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            work: mul(mul(2, conversions)?, self.work)?,
            ..self
        })
    }
    pub(super) fn retained(self) -> u64 {
        size_of::<Self>() as u64
    }
    /// Raw predecode conservatively measured every library once, before owning
    /// source matching was possible. Account every actual Host source use now;
    /// no fixed source count or special library selects this multiplier.
    pub(super) fn for_source_uses(self, sources: u64) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            work: mul(self.work, add(sources, 1)?)?,
            source_uses: sources,
            ..self
        })
    }
}
pub(super) fn digest_bound(
    shape: JsonOwning,
    types: u64,
    members: u64,
) -> Result<TypeResolutionMetrics, ProjectCommandError> {
    let JsonOwning {
        bytes,
        string_bytes,
        values,
        entries,
        ..
    } = shape;
    let wire = add(mul(string_bytes, 6)?, mul(add(values, entries)?, 32)?)?;
    let stage = sum(&[mul(bytes, 6)?, mul(wire, 4)?, 512])?;
    let elements = add(types, members)?;
    let tree_levels = levels(add(elements, values)?);
    let dfs = mul(types, add(types, members)?)?;
    let lookup = mul(values, add(types, members)?)?;
    let id_visits = add(add(dfs, lookup)?, elements)?;
    let id_work = mul(mul(id_visits, tree_levels)?, 4 * 16)?;
    let names = mul(mul(string_bytes, tree_levels)?, 2)?;
    Ok(TypeResolutionMetrics {
        work: sum(&[stage, mul(bytes, types)?, id_work, names, mul(wire, 8)?])?,
        stage,
        // The owning shape serializer may format bounded scalar IDs/numbers;
        // stage is reserved by build before that serializer is invoked.
        shape_visit_work: add(bytes, mul(add(values, entries)?, 64)?)?,
        ..Default::default()
    })
}
pub(super) fn identity_scan(
    id_len: usize,
    version_len: usize,
) -> Result<TypeResolutionMetrics, ProjectCommandError> {
    // The current compiler clones LibrarySpec::identity for each candidate,
    // including mismatches. Missing sources therefore still pay the full scan.
    let text = add(id_len as u64, version_len as u64)?;
    Ok(TypeResolutionMetrics {
        work: add(mul(text, 4)?, 2 * 32 + 16)?,
        stage: add(mul(text, 2)?, 2 * 32)?,
        ..Default::default()
    })
}
/// Full publication/package comparison is a lookup key, never authorization.
/// The type digest still has to be computed and checked by the normal compiler.
pub(super) fn complete_source_matches(
    source: &blueprint::LibraryTypeSource,
    import: &blueprint_definition::LibraryImport,
) -> bool {
    if source.identity().id != import.library.id
        || source.identity().namespace != import.library.namespace
        || source.identity().version != import.library.version
        || source.package_source() != import.package_source
    {
        return false;
    }
    // Empty callable lists contain no publication candidate; they cannot invent
    // a type source by matching a library name alone.
    import.callables.iter().any(
        |callable| match (source.publication(), &callable.implementation) {
            (
                blueprint::LibraryTypePublication::Builtin { release, targets },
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
                blueprint::LibraryTypePublication::Wasm { package_digest },
                blueprint_definition::function_library::ImplementationRef::Wasm {
                    package_digest: actual,
                    ..
                },
            ) => package_digest == actual,
            _ => false,
        },
    )
}
/// `prepaid_shape_work` comes from the already bounded raw/schema source
/// inspector or an existing native source projection, never a payload claim.
/// Reserve it and scalar scratch before running the owning-shape serializer.
/// The caller binds the returned numbers to those same immutable records and
/// the full catalog identity; public title/enabled/move do not change them.
pub(super) fn build(
    definition: &BlueprintDefinition,
    specs: &[HostOperationSpec],
    prepaid_shape_work: u64,
    mut reserve: impl FnMut(CatalogPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<TypeResolutionMetrics, ProjectCommandError> {
    reserve(CatalogPreparationCost {
        work_units: prepaid_shape_work,
        staged_bytes: 72,
    })?;
    let mut total = TypeResolutionMetrics {
        library_records: definition.library_imports.len() as u64,
        stage: 512,
        ..Default::default()
    };
    // First count actual uses without allocating a source set. Repeated uses are
    // intentionally paid; no unproved source deduplication hides constructor work.
    for spec in specs {
        reserve(CatalogPreparationCost {
            work_units: 1,
            staged_bytes: 0,
        })?;
        for ports in [&spec.inputs, &spec.outputs] {
            for index in 0..ports.len() {
                reserve(CatalogPreparationCost {
                    work_units: 1,
                    staged_bytes: 0,
                })?;
                if matches!(&ports[index].ty, ValueType::Typed(_)) {
                    total.source_uses = add(total.source_uses, 1)?;
                    total.work = add(total.work, 256)?;
                }
            }
        }
    }
    for import in &definition.library_imports {
        reserve(CatalogPreparationCost {
            work_units: 1,
            staged_bytes: 0,
        })?;
        let library = &import.library;
        let mut candidates = 0;
        for spec in specs {
            reserve(CatalogPreparationCost {
                work_units: 1,
                staged_bytes: 0,
            })?;
            for ports in [&spec.inputs, &spec.outputs] {
                for index in 0..ports.len() {
                    reserve(CatalogPreparationCost {
                        work_units: 1,
                        staged_bytes: 0,
                    })?;
                    let ValueType::Typed(key) = &ports[index].ty else {
                        continue;
                    };
                    // Definition-qualified sources compare complete identity;
                    // they do not trigger an unrelated external library digest.
                    let TypeSource::Library(source) = &key.source else {
                        continue;
                    };
                    reserve(CatalogPreparationCost {
                        work_units: 1,
                        staged_bytes: 0,
                    })?;
                    let scan = identity_scan(library.id.len(), library.version.len())?;
                    total.merge(scan)?;
                    let source_text = sum(&[
                        source.identity().id.len() as u64,
                        source.identity().version.len() as u64,
                        source.contract_version().len() as u64,
                        source.contract_digest().len() as u64,
                    ])?;
                    reserve(CatalogPreparationCost {
                        work_units: add(scan.work, mul(source_text, 2)?)?,
                        staged_bytes: 0,
                    })?;
                    // Current signatures resolver reaches the digest after this
                    // identity/package check, even if publication later differs.
                    // Charge this broader real candidate set; never lower cost
                    // by applying a stricter cache-key predicate than execution.
                    if source.identity().id == library.id
                        && source.identity().namespace == library.namespace
                        && source.identity().version == library.version
                        && source.package_source() == import.package_source
                    {
                        candidates = add(candidates, 1)?;
                    }
                }
            }
        }
        {
            // Author validation resolves every retained import even when no
            // Host port currently refers to it. Add that real source pass.
            let candidates = add(candidates, 1)?;
            let shape = json_owning::measure(library)?;
            let members = library.types.iter().try_fold(0u64, |count, declaration| {
                let width = match &declaration.body {
                    TypeDeclarationKind::Array { .. } => 1,
                    TypeDeclarationKind::Struct { fields } => fields.len(),
                    TypeDeclarationKind::Enum { variants } => variants.len(),
                };
                add(count, width as u64)
            })?;
            let fee = digest_bound(shape, library.types.len() as u64, members)?;
            total.work = add(total.work, mul(candidates, fee.work)?)?;
            total.stage = total.stage.max(fee.stage);
            total.shape_visit_work = add(total.shape_visit_work, fee.shape_visit_work)?;
        }
    }
    // Definition-local named types use the same structural validation model;
    // their source identity remains the definition, never a fabricated library.
    if !definition.types.is_empty() {
        let shape = json_owning::measure(&definition.types)?;
        let members = definition
            .types
            .iter()
            .try_fold(0u64, |count, declaration| {
                let width = match &declaration.body {
                    TypeDeclarationKind::Array { .. } => 1,
                    TypeDeclarationKind::Struct { fields } => fields.len(),
                    TypeDeclarationKind::Enum { variants } => variants.len(),
                };
                add(count, width as u64)
            })?;
        total.merge(digest_bound(shape, definition.types.len() as u64, members)?)?;
    }
    Ok(total)
}
