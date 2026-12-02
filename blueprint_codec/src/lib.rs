//! Explicit, bounded release codecs for Blueprint programs and instance bindings.
//! Decoding verifies static contracts; execution authorization belongs to the Player.
mod candidate;
pub use candidate::{ProgramDecodeCandidate, ProgramDecodeCost};
mod convert;
mod data;
mod preflight;
mod program;
mod source_metadata;
mod special;
use blueprint as bp;
use blueprint_definition as def;
use cell_blueprint_function::LibraryCatalogEntry;
use convert::*;
use data::*;
use program::ProgramData;
use serde::{Deserialize, Serialize};
pub use source_metadata::{SOURCE_SCHEMA_ID, decode_source_metadata, encode_source_metadata};
use std::{collections::BTreeMap, sync::Arc};

pub const PROGRAM_SCHEMA_ID: &str = "cell.blueprint_runtime_program";
pub const BINDING_PLAN_SCHEMA_ID: &str = "cell.blueprint_runtime_binding_plan";
pub const SCHEMA_VERSION: u32 = 1;
pub const PROGRAM_ABI: u32 = 1;
#[derive(Clone, Copy, Debug)]
pub struct ProgramCodecLimits {
    pub bytes: usize,
    pub items: usize,
    pub depth: usize,
}
impl Default for ProgramCodecLimits {
    fn default() -> Self {
        Self {
            bytes: 32 * 1024 * 1024,
            items: 1_000_000,
            depth: 96,
        }
    }
}
/// Only frozen metadata; no author documents, compiler or runtime function pointers.
pub struct ProgramEncodeContext<'a> {
    pub library_catalog: &'a [LibraryCatalogEntry],
}
impl Default for ProgramEncodeContext<'_> {
    fn default() -> Self {
        Self {
            library_catalog: &[],
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogData {
    library: def::function_library::LibrarySpec,
    reference: def::function_library::ExactCallableRef,
    package_source: Option<def::LibraryPackageSource>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgramEnvelope {
    schema_id: String,
    schema_version: u32,
    program_abi: u32,
    libraries: Vec<CatalogData>,
    program: ProgramData,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingPlanEnvelope {
    schema_id: String,
    schema_version: u32,
    program_abi: u32,
    plan: InstanceBindingPlanData,
}
fn context<'a>(
    catalog: &'a [LibraryCatalogEntry],
    limits: ProgramCodecLimits,
) -> EncodeContext<'a> {
    let definition_limits = def::DefinitionLimits::default();
    EncodeContext {
        catalog,
        remaining_graphs: definition_limits.graphs,
        remaining_nodes: definition_limits.nodes,
        remaining_pins: definition_limits.ports,
        calls: vec![],
        remaining: limits.items.min(1_000_000),
        depth: 0,
    }
}
fn decode_context(limits: ProgramCodecLimits) -> DecodeContext {
    DecodeContext {
        types: BTreeMap::new(),
        catalog: vec![],
        allowed_sources: vec![],
        remaining_nodes: def::DefinitionLimits::default().nodes,
        remaining_pins: def::DefinitionLimits::default().ports,
        calls: vec![],
        remaining: limits.items.min(1_000_000),
        depth: 0,
    }
}
fn envelope(id: &str, version: u32, abi: u32, expected: &str) -> Result<(), String> {
    if id != expected || version != SCHEMA_VERSION || abi != PROGRAM_ABI {
        return Err("unsupported Blueprint release schema or program ABI".into());
    }
    Ok(())
}
fn validate_catalog(catalog: &[LibraryCatalogEntry]) -> Result<(), String> {
    if catalog.len() > 4096 {
        return Err("release library catalog budget exceeded".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for entry in catalog {
        entry.validate()?;
        let digest = cell_blueprint_function::contract_digest(
            &entry.library,
            &entry.reference.identity.function_id,
        )
        .map_err(|e| e.to_string())?;
        if digest != entry.reference.identity.contract_digest {
            return Err("release library contract digest mismatch".into());
        }
        // Exact references have serde encoding; structural preflight rejects field duplication.
        let key = serde_json::to_string(&(&entry.reference, &entry.package_source))
            .map_err(|e| e.to_string())?;
        if !seen.insert(key) {
            return Err("duplicate release library catalog identity".into());
        }
    }
    Ok(())
}
/// Encode every executable NodeKind and required contract, excluding canvas and process state.
pub fn encode_program(
    program: &bp::CompiledProgram,
    inputs: ProgramEncodeContext<'_>,
    limits: ProgramCodecLimits,
) -> Result<Vec<u8>, String> {
    if program.definition_source.is_none() {
        return Err("release program requires an exact saved definition source".into());
    }
    program.validate()?;
    validate_catalog(inputs.library_catalog)?;
    let mut c = context(inputs.library_catalog, limits);
    c.calls = program.required_library_calls.clone();
    let dto = program.encode(&mut c)?;
    let libraries = inputs
        .library_catalog
        .iter()
        .map(|e| CatalogData {
            library: (*e.library).clone(),
            reference: e.reference.clone(),
            package_source: e.package_source,
        })
        .collect();
    let data = ProgramEnvelope {
        schema_id: PROGRAM_SCHEMA_ID.into(),
        schema_version: SCHEMA_VERSION,
        program_abi: PROGRAM_ABI,
        libraries,
        program: dto,
    };
    let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    preflight::check(&bytes, limits)?;
    Ok(bytes)
}
/// Static validation is not execution permission. Player checks implementations/capabilities.
pub fn decode_program(
    bytes: &[u8],
    limits: ProgramCodecLimits,
) -> Result<Arc<bp::CompiledProgram>, String> {
    Ok(decode_prepared_program(bytes, limits)?.program().clone())
}
/// Preserve checked runtime indexes when the caller installs a prepared payload directly.
pub fn decode_prepared_program(
    bytes: &[u8],
    limits: ProgramCodecLimits,
) -> Result<Arc<bp::PreparedProgram>, String> {
    let candidate = decode_program_candidate(bytes, limits)?;
    let credits = candidate.cost().derived_credits;
    candidate.into_prepared_program(credits)
}
/// Parse strict bounded DTOs once; the opaque candidate must be admitted by
/// the package before it can allocate executable nodes and prepared indexes.
pub fn decode_program_candidate(
    bytes: &[u8],
    limits: ProgramCodecLimits,
) -> Result<ProgramDecodeCandidate, String> {
    preflight::check(bytes, limits)?;
    let data: ProgramEnvelope = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    envelope(
        &data.schema_id,
        data.schema_version,
        data.program_abi,
        PROGRAM_SCHEMA_ID,
    )?;
    let cost = candidate::measure(&data, bytes.len())?;
    Ok(ProgramDecodeCandidate { data, limits, cost })
}

pub fn encode_binding_plan(
    plan: &bp::InstanceBindingPlan,
    program: &bp::CompiledProgram,
    limits: ProgramCodecLimits,
) -> Result<Vec<u8>, String> {
    validate_plan(plan, program)?;
    let data = BindingPlanEnvelope {
        schema_id: BINDING_PLAN_SCHEMA_ID.into(),
        schema_version: SCHEMA_VERSION,
        program_abi: PROGRAM_ABI,
        plan: plan.encode(&mut context(&[], limits))?,
    };
    let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    preflight::check(&bytes, limits)?;
    Ok(bytes)
}
pub fn decode_binding_plan(
    bytes: &[u8],
    program: &bp::CompiledProgram,
    limits: ProgramCodecLimits,
) -> Result<bp::InstanceBindingPlan, String> {
    preflight::check(bytes, limits)?;
    let data: BindingPlanEnvelope = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    envelope(
        &data.schema_id,
        data.schema_version,
        data.program_abi,
        BINDING_PLAN_SCHEMA_ID,
    )?;
    let mut c = decode_context(limits);
    c.types = program.types.clone();
    c.allowed_sources = program
        .library_type_sources
        .values()
        .chain(
            program
                .public_signatures
                .values()
                .chain(program.import_signatures.values())
                .flat_map(|s| s.library_type_sources.values()),
        )
        .cloned()
        .collect();
    c.allowed_sources.extend(
        program
            .types
            .keys()
            .filter_map(|key| key.source.library())
            .cloned(),
    );
    let plan = bp::InstanceBindingPlan::decode(data.plan, &mut c)?;
    validate_plan(&plan, program)?;
    Ok(plan)
}
fn validate_plan(
    plan: &bp::InstanceBindingPlan,
    program: &bp::CompiledProgram,
) -> Result<(), String> {
    if program.definition_source != Some(plan.definition_source)
        || plan.binding_owner.project != plan.endpoint_source.project
        || plan.binding_owner.asset != plan.endpoint_source.resource
        || plan.bindings.len() != program.required_bindings.len()
    {
        return Err("release instance source or binding set mismatch".into());
    }
    for (id, required) in &program.required_bindings {
        match (required, plan.bindings.get(id)) {
            (
                bp::CompiledBindingRequirement::Local { object_kind },
                Some(bp::ResolvedBinding::Local(local)),
            ) if *object_kind == local.kind && local.owner == plan.binding_owner => {}
            (
                bp::CompiledBindingRequirement::Resource { resource_kind },
                Some(bp::ResolvedBinding::Resource(resource)),
            ) if *resource_kind == resource.kind => {}
            _ => return Err("release instance binding contract mismatch".into()),
        }
    }
    for (id, value) in &plan.initial_values {
        let (ty, _) = program
            .variables
            .get(id)
            .ok_or("release initial value names an unknown variable")?;
        bp::validate_typed_value(&program.types, ty, value, Default::default())?;
    }
    for (variable, binding) in &plan.variable_bindings {
        if !program.variables.contains_key(variable) || !plan.bindings.contains_key(binding) {
            return Err("release variable binding is undeclared".into());
        }
    }
    if plan.imports.len() != program.import_templates.len() {
        return Err("release import set mismatch".into());
    }
    for (id, resolved) in &plan.imports {
        let template = program
            .import_templates
            .get(id)
            .ok_or("unknown release interface import")?;
        let expected = program
            .import_signatures
            .get(id)
            .ok_or("release interface lacks frozen signature")?;
        if resolved.qualified != template.signature.qualified
            || resolved.signature != *expected
            || resolved.definition_source != expected.definition_source
            || resolved.binding_owner.project != resolved.endpoint_source.project
            || resolved.binding_owner.asset != resolved.endpoint_source.resource
        {
            return Err("release interface endpoint differs from frozen contract".into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests;

/// Stable nested Program-ABI contract projection, shared by publisher and host.
/// This is not a separate envelope or an execution grant.
pub fn encode_host_contract(
    spec: &bp::HostOperationSpec,
    limits: ProgramCodecLimits,
) -> Result<Vec<u8>, String> {
    spec.validate()?;
    let data = spec.encode(&mut context(&[], limits))?;
    let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    preflight::check(&bytes, limits)?;
    Ok(bytes)
}
/// Uses the existing domain-owned stable operation identifier.
pub fn host_contract_key(operation: def::HostOperation) -> &'static str {
    operation.identifier()
}
/// Stable domain-owned implementation declaration bytes used by Manifest contracts.
pub fn encode_function_implementation(
    reference: &def::function_library::ImplementationRef,
    limits: ProgramCodecLimits,
) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(reference).map_err(|e| e.to_string())?;
    preflight::check(&bytes, limits)?;
    Ok(bytes)
}
