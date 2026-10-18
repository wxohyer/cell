use std::collections::{BTreeMap, BTreeSet};

use db::{AssetId, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{ReaderLimits, ReleaseError, Result};

pub const MANIFEST_SCHEMA_ID: &str = "cell.runtime_package";
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
/// Reserved for a future implementation. No current Cell profile supports it.
pub const RESERVED_PATHTRACE_CAPABILITY: &str = "render.pathtrace";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceKey {
    pub source_project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainCodec {
    pub id: String,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowDefaults {
    pub width: u32,
    pub height: u32,
    pub resizable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Application {
    pub id: ProjectId,
    pub title: String,
    pub entry_resource: ResourceKey,
    pub window_defaults: Option<WindowDefaults>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractRequirement {
    pub id: String,
    pub version: u32,
    pub sha256: BlobId,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExactFunctionImplementation {
    pub library: String,
    pub function_id: String,
    pub version: String,
    pub contract_sha256: BlobId,
    pub implementation_sha256: BlobId,
    pub profile: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeContract {
    pub program_abi: u32,
    pub required_domain_codecs: Vec<DomainCodec>,
    pub required_host_specs: Vec<ContractRequirement>,
    pub exact_function_implementations: Vec<ExactFunctionImplementation>,
    pub required_capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetProfile {
    pub id: String,
    pub required_capabilities: Vec<String>,
    pub resource_formats: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceVariant {
    pub id: String,
    pub target_profile: String,
    pub requires: Vec<String>,
    /// Payload order has domain meaning and is preserved in logical identity.
    pub payload_chunks: Vec<String>,
    /// Smaller numbers are preferred. Ties are rejected within a profile.
    pub fallback_order: u32,
}

/// Neutral physical links; the Blueprint codec validates complete source,
/// definition, slot, target and import identity, without container dependencies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BehaviorRecord {
    pub program_chunk: String,
    pub binding_plan_chunk: String,
}

/// A precompiled per-mount initializer, owned by its parent resource. Domain
/// loading cross-checks the actual UI instance, target and binding program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstructorBindingRecord {
    pub instance: cell_id::CellId,
    pub target: ResourceKey,
    pub binding_plan_chunk: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceRecord {
    pub key: ResourceKey,
    pub kind: String,
    pub domain_codec: DomainCodec,
    pub runtime_descriptor_chunk: String,
    pub behavior: Option<BehaviorRecord>,
    pub constructor_bindings: Vec<ConstructorBindingRecord>,
    pub dependencies: Vec<ResourceKey>,
    pub variants: Vec<ResourceVariant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DynamicResourceSet {
    pub id: String,
    pub resources: Vec<ResourceKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkCodec {
    None,
    Deflate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkRole {
    RuntimeDescriptor,
    RuntimePayload,
    License,
    Symbols,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkRecord {
    pub id: String,
    pub role: ChunkRole,
    pub offset: u64,
    pub stored_length: u64,
    pub decoded_length: u64,
    pub codec: ChunkCodec,
    pub stored_sha256: BlobId,
    pub decoded_sha256: BlobId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_id: String,
    pub schema_version: u32,
    pub content_id: BlobId,
    pub application: Application,
    pub runtime_contract: RuntimeContract,
    pub target_profiles: Vec<TargetProfile>,
    pub resources: Vec<ResourceRecord>,
    pub dynamic_resource_sets: Vec<DynamicResourceSet>,
    pub startup_set: Vec<ResourceKey>,
    pub chunks: Vec<ChunkRecord>,
    pub optional_symbols: Vec<String>,
    pub license_chunks: Vec<String>,
}

fn unique<T: Ord>(items: impl IntoIterator<Item = T>, what: &str) -> Result<()> {
    let mut seen = BTreeSet::new();
    for item in items {
        if !seen.insert(item) {
            return Err(ReleaseError::InvalidStructure(format!("duplicate {what}")));
        }
    }
    Ok(())
}

fn identifier(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err(ReleaseError::InvalidStructure(
            "empty, oversized or control-bearing identifier".into(),
        ));
    }
    Ok(())
}

fn sorted<T: Ord + Clone>(items: &[T]) -> Vec<T> {
    let mut result = items.to_vec();
    result.sort();
    result
}

impl Manifest {
    /// Structural and reference checks, before any domain payload is decoded.
    /// `payload_start` and `package_length` come from the validated Header.
    pub fn validate(
        &self,
        limits: &ReaderLimits,
        payload_start: u64,
        package_length: u64,
    ) -> Result<()> {
        limits.validate()?;
        if self.schema_id != MANIFEST_SCHEMA_ID || self.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(ReleaseError::UnsupportedFormat(
                "manifest schema identity/version".into(),
            ));
        }
        if self.resources.len() > limits.max_resources || self.chunks.len() > limits.max_chunks {
            return Err(ReleaseError::BudgetExceeded("resource/chunk count".into()));
        }
        if self.resources.is_empty()
            || self.target_profiles.is_empty()
            || self.runtime_contract.program_abi == 0
        {
            return Err(ReleaseError::InvalidStructure(
                "empty resources/profiles or zero program ABI".into(),
            ));
        }
        if let Some(window) = &self.application.window_defaults
            && (window.width == 0
                || window.height == 0
                || window.width > 16384
                || window.height > 16384)
        {
            return Err(ReleaseError::InvalidStructure("window dimensions".into()));
        }
        unique(self.chunks.iter().map(|chunk| &chunk.id), "chunk id")?;
        unique(
            self.resources.iter().map(|resource| &resource.key),
            "resource key",
        )?;
        unique(
            self.target_profiles.iter().map(|profile| &profile.id),
            "target profile",
        )?;
        unique(
            self.dynamic_resource_sets.iter().map(|set| &set.id),
            "dynamic set",
        )?;
        unique(
            self.runtime_contract
                .required_domain_codecs
                .iter()
                .map(|codec| &codec.id),
            "domain codec",
        )?;
        unique(
            self.runtime_contract
                .required_host_specs
                .iter()
                .map(|host| &host.id),
            "Host contract",
        )?;
        unique(
            &self.runtime_contract.exact_function_implementations,
            "function implementation",
        )?;
        unique(
            &self.runtime_contract.required_capabilities,
            "required capability",
        )?;
        for capability in &self.runtime_contract.required_capabilities {
            identifier(capability)?;
        }
        for codec in &self.runtime_contract.required_domain_codecs {
            identifier(&codec.id)?;
            if codec.version == 0 {
                return Err(ReleaseError::InvalidStructure("zero domain version".into()));
            }
        }
        for contract in &self.runtime_contract.required_host_specs {
            identifier(&contract.id)?;
            if contract.version == 0 {
                return Err(ReleaseError::InvalidStructure("zero Host version".into()));
            }
        }
        for function in &self.runtime_contract.exact_function_implementations {
            identifier(&function.library)?;
            identifier(&function.function_id)?;
            identifier(&function.version)?;
            identifier(&function.profile)?;
        }
        let chunks: BTreeMap<_, _> = self
            .chunks
            .iter()
            .map(|chunk| (chunk.id.as_str(), chunk))
            .collect();
        let resources: BTreeSet<_> = self
            .resources
            .iter()
            .map(|resource| &resource.key)
            .collect();
        let profiles: BTreeSet<_> = self
            .target_profiles
            .iter()
            .map(|profile| profile.id.as_str())
            .collect();
        let codecs: BTreeSet<_> = self
            .runtime_contract
            .required_domain_codecs
            .iter()
            .collect();
        let mut referenced = BTreeSet::new();
        let mut ranges = Vec::new();
        for chunk in &self.chunks {
            identifier(&chunk.id)?;
            if chunk.decoded_length > limits.max_decoded_chunk_bytes
                || chunk.stored_length > limits.max_payload_bytes_in_flight
            {
                return Err(ReleaseError::BudgetExceeded(format!(
                    "chunk {} length",
                    chunk.id
                )));
            }
            let end = chunk
                .offset
                .checked_add(chunk.stored_length)
                .ok_or_else(|| {
                    ReleaseError::InvalidStructure(format!("chunk {} range overflow", chunk.id))
                })?;
            if chunk.offset % 8 != 0 || chunk.offset < payload_start || end > package_length {
                return Err(ReleaseError::InvalidStructure(format!(
                    "chunk {} range/alignment",
                    chunk.id
                )));
            }
            if chunk.codec == ChunkCodec::None
                && (chunk.stored_length != chunk.decoded_length
                    || chunk.stored_sha256 != chunk.decoded_sha256)
            {
                return Err(ReleaseError::InvalidStructure(format!(
                    "uncompressed chunk {} metadata",
                    chunk.id
                )));
            }
            if chunk.stored_length != 0 {
                ranges.push((chunk.offset, end));
            }
        }
        ranges.sort();
        if ranges.windows(2).any(|range| range[0].1 > range[1].0) {
            return Err(ReleaseError::InvalidStructure(
                "overlapping chunk ranges".into(),
            ));
        }
        let mut use_chunk = |id: &str, role: ChunkRole| -> Result<()> {
            let chunk = chunks
                .get(id)
                .ok_or_else(|| ReleaseError::InvalidReference(format!("chunk {id}")))?;
            if chunk.role != role {
                return Err(ReleaseError::InvalidReference(format!("chunk {id} role")));
            }
            referenced.insert(id.to_owned());
            Ok(())
        };
        for profile in &self.target_profiles {
            identifier(&profile.id)?;
            unique(&profile.required_capabilities, "profile capability")?;
            unique(&profile.resource_formats, "profile resource format")?;
            for value in profile
                .required_capabilities
                .iter()
                .chain(&profile.resource_formats)
            {
                identifier(value)?;
            }
        }
        for resource in &self.resources {
            identifier(&resource.kind)?;
            if !codecs.contains(&resource.domain_codec) {
                return Err(ReleaseError::InvalidReference(
                    "resource domain codec absent from contract".into(),
                ));
            }
            use_chunk(
                &resource.runtime_descriptor_chunk,
                ChunkRole::RuntimeDescriptor,
            )?;
            if let Some(behavior) = &resource.behavior {
                let program = chunks.get(behavior.program_chunk.as_str()).ok_or_else(|| {
                    ReleaseError::InvalidReference(format!(
                        "behavior program {}",
                        behavior.program_chunk
                    ))
                })?;
                if !matches!(
                    program.role,
                    ChunkRole::RuntimeDescriptor | ChunkRole::RuntimePayload
                ) {
                    return Err(ReleaseError::InvalidReference(
                        "behavior program chunk role".into(),
                    ));
                }
                use_chunk(&behavior.program_chunk, program.role)?;
                use_chunk(&behavior.binding_plan_chunk, ChunkRole::RuntimePayload)?;
            }

            unique(
                resource
                    .constructor_bindings
                    .iter()
                    .map(|binding| binding.instance),
                "constructor instance",
            )?;
            for binding in &resource.constructor_bindings {
                if !resources.contains(&binding.target) {
                    return Err(ReleaseError::InvalidReference(
                        "constructor target resource".into(),
                    ));
                }
                use_chunk(&binding.binding_plan_chunk, ChunkRole::RuntimePayload)?;
            }
            unique(&resource.dependencies, "resource dependency")?;
            for dependency in &resource.dependencies {
                if !resources.contains(dependency) {
                    return Err(ReleaseError::InvalidReference("resource dependency".into()));
                }
            }
            unique(
                resource.variants.iter().map(|variant| &variant.id),
                "variant id",
            )?;
            unique(
                resource
                    .variants
                    .iter()
                    .map(|variant| (&variant.target_profile, variant.fallback_order)),
                "variant fallback order",
            )?;
            for variant in &resource.variants {
                identifier(&variant.id)?;
                unique(&variant.requires, "variant capability")?;
                for capability in &variant.requires {
                    identifier(capability)?;
                }
                if !profiles.contains(variant.target_profile.as_str()) {
                    return Err(ReleaseError::InvalidReference(
                        "variant target profile".into(),
                    ));
                }
                for chunk in &variant.payload_chunks {
                    use_chunk(chunk, ChunkRole::RuntimePayload)?;
                }
            }
        }
        unique(&self.optional_symbols, "optional symbols")?;
        for chunk in &self.optional_symbols {
            use_chunk(chunk, ChunkRole::Symbols)?;
        }
        unique(&self.license_chunks, "license chunks")?;
        for chunk in &self.license_chunks {
            use_chunk(chunk, ChunkRole::License)?;
        }
        if referenced.len() != chunks.len() {
            return Err(ReleaseError::InvalidReference(
                "unreferenced physical chunk".into(),
            ));
        }
        for set in &self.dynamic_resource_sets {
            identifier(&set.id)?;
            unique(&set.resources, "dynamic resource")?;
            for resource in &set.resources {
                if !resources.contains(resource) {
                    return Err(ReleaseError::InvalidReference("dynamic resource".into()));
                }
            }
        }
        unique(&self.startup_set, "startup resource")?;
        let startup: BTreeSet<_> = self.startup_set.iter().collect();
        if !resources.contains(&self.application.entry_resource)
            || !startup.contains(&self.application.entry_resource)
        {
            return Err(ReleaseError::InvalidReference(
                "entry missing from resource/startup set".into(),
            ));
        }
        for resource in &self.startup_set {
            if !resources.contains(resource) {
                return Err(ReleaseError::InvalidReference("startup resource".into()));
            }
        }
        for resource in &self.resources {
            if startup.contains(&resource.key)
                && resource
                    .dependencies
                    .iter()
                    .any(|key| !startup.contains(key))
            {
                return Err(ReleaseError::InvalidReference(
                    "startup dependency is not prepared".into(),
                ));
            }
        }
        Ok(())
    }

    /// SHA-256 of JCS logical projection. Physical ids are resolved to decoded
    /// content tuples; no physical index field or debug symbol enters this value.
    pub fn compute_content_id(&self) -> Result<BlobId> {
        let chunks: BTreeMap<_, _> = self
            .chunks
            .iter()
            .map(|chunk| (chunk.id.as_str(), chunk))
            .collect();
        unique(self.chunks.iter().map(|chunk| &chunk.id), "chunk id")?;
        let tuple = |id: &str| -> Result<Value> {
            let chunk = chunks
                .get(id)
                .ok_or_else(|| ReleaseError::InvalidReference(format!("chunk {id}")))?;
            Ok(
                json!({"role": chunk.role, "decoded_length": chunk.decoded_length, "decoded_sha256": chunk.decoded_sha256}),
            )
        };
        let mut resources = self.resources.iter().collect::<Vec<_>>();
        resources.sort_by_key(|resource| &resource.key);
        let resources = resources.into_iter().map(|resource| {
            let mut variants = resource.variants.iter().collect::<Vec<_>>();
            variants.sort_by_key(|variant| &variant.id);
            let variants = variants.into_iter().map(|variant| -> Result<Value> {
                let payloads = variant.payload_chunks.iter().map(|id| tuple(id)).collect::<Result<Vec<_>>>()?;
                Ok(json!({"id": variant.id, "target_profile": variant.target_profile,
                    "requires": sorted(&variant.requires), "payloads": payloads, "fallback_order": variant.fallback_order}))
            }).collect::<Result<Vec<_>>>()?;
            let mut constructor_bindings = resource.constructor_bindings.iter().collect::<Vec<_>>();
            constructor_bindings.sort_by_key(|binding| binding.instance);
            let constructor_bindings = constructor_bindings.into_iter().map(|binding| -> Result<Value> {
                Ok(json!({"instance":binding.instance,"target":binding.target,"binding_plan":tuple(&binding.binding_plan_chunk)?}))
            }).collect::<Result<Vec<_>>>()?;
            Ok(json!({"key": resource.key, "kind": resource.kind, "domain_codec": resource.domain_codec,
                "runtime_descriptor": tuple(&resource.runtime_descriptor_chunk)?,
                "behavior": match &resource.behavior {
                    Some(behavior) => Some(json!({"program":tuple(&behavior.program_chunk)?, "binding_plan":tuple(&behavior.binding_plan_chunk)?})),
                    None => None,
                },
                "constructor_bindings": constructor_bindings,
                "dependencies": sorted(&resource.dependencies), "variants": variants}))
        }).collect::<Result<Vec<Value>>>()?;
        let mut profiles = self.target_profiles.iter().collect::<Vec<_>>();
        profiles.sort_by_key(|profile| &profile.id);
        let profiles = profiles.into_iter().map(|profile| json!({"id": profile.id,
            "required_capabilities": sorted(&profile.required_capabilities), "resource_formats": sorted(&profile.resource_formats)})).collect::<Vec<_>>();
        let mut dynamic = self.dynamic_resource_sets.iter().collect::<Vec<_>>();
        dynamic.sort_by_key(|set| &set.id);
        let dynamic = dynamic
            .into_iter()
            .map(|set| json!({"id": set.id, "resources": sorted(&set.resources)}))
            .collect::<Vec<_>>();
        let mut licenses = self
            .license_chunks
            .iter()
            .map(|id| tuple(id))
            .collect::<Result<Vec<_>>>()?;
        // License references form a set. Sort by their canonical content tuple,
        // independent of the physical chunk id and its order in the index.
        let mut license_keys = licenses
            .drain(..)
            .map(|value| Ok((serde_json_canonicalizer::to_vec(&value)?, value)))
            .collect::<Result<Vec<_>>>()?;
        license_keys.sort_by(|a, b| a.0.cmp(&b.0));
        let licenses = license_keys
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>();
        let contract = &self.runtime_contract;
        let projection = json!({
            "schema_id": self.schema_id, "schema_version": self.schema_version,
            "application": self.application,
            "runtime_contract": {"program_abi": contract.program_abi,
                "required_domain_codecs": sorted(&contract.required_domain_codecs),
                "required_host_specs": sorted(&contract.required_host_specs),
                "exact_function_implementations": sorted(&contract.exact_function_implementations),
                "required_capabilities": sorted(&contract.required_capabilities)},
            "target_profiles": profiles, "resources": resources,
            "dynamic_resource_sets": dynamic, "startup_set": sorted(&self.startup_set), "licenses": licenses
        });
        Ok(BlobId::for_bytes(&serde_json_canonicalizer::to_vec(
            &projection,
        )?))
    }

    /// Validates host capabilities without interpreting domain DTOs. Pathtrace
    /// remains explicitly unsupported even if accidentally offered by a host.
    pub fn require_profile(&self, profile_id: &str, supported: &BTreeSet<String>) -> Result<()> {
        let profile = self
            .target_profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .ok_or_else(|| {
                ReleaseError::UnsupportedCapability(format!("target profile {profile_id}"))
            })?;
        for requirement in self
            .runtime_contract
            .required_capabilities
            .iter()
            .chain(&profile.required_capabilities)
        {
            if requirement == RESERVED_PATHTRACE_CAPABILITY || !supported.contains(requirement) {
                return Err(ReleaseError::UnsupportedCapability(requirement.clone()));
            }
        }
        Ok(())
    }
}
