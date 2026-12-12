//! Unified `cell.node.v2` WASM static validator and native binary-frame executor.
//!
//! Instead of maintaining separate validators and runners per business profile,
//! `cell.node.v2` validates one core WASM ABI and gates host imports purely by
//! the module's declared orthogonal `Capability` set.

use crate::profile::{ModuleError, ModuleErrorKind, scalar_features};
use cell_blueprint_function::node_v2::{Capability, NodeContractV2, UNIFIED_NODE_V2_PROFILE};
use cell_blueprint_function::object::{OBJECT_SECTION, ObjectApi};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use wasm_encoder::{CustomSection, RawSection};
use wasmparser::{
    ExternalKind, Parser, Payload, TypeRef,
    ValType::{F32, I32},
    Validator,
};

pub const NODE_V2_SECTION_NAME: &str = "cell.node.v2";
pub const MAX_NODE_V2_MODULE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_NODE_V2_MANIFEST_BYTES: usize = 512 * 1024;

/// Appends a validated `cell.node.v2` custom manifest section to raw core WASM bytes
/// and immediately re-validates the sealed module.
pub fn seal_node_v2_module(
    raw_wasm: &[u8],
    manifest: &NodeModuleManifestV2,
) -> Result<ValidatedNodeV2Module, ModuleError> {
    seal(raw_wasm, manifest, None)
}

fn object_manifest(api: &ObjectApi) -> Result<NodeModuleManifestV2, ModuleError> {
    Ok(NodeModuleManifestV2 {
        profile: UNIFIED_NODE_V2_PROFILE.into(),
        capabilities: vec![],
        nodes: api
            .nodes()
            .map_err(|e| ModuleError::new(ModuleErrorKind::Contract, e.to_string()))?,
    })
}

pub fn seal_object_module(
    raw_wasm: &[u8],
    api: &ObjectApi,
) -> Result<ValidatedNodeV2Module, ModuleError> {
    seal(raw_wasm, &object_manifest(api)?, Some(api))
}

fn seal(
    raw_wasm: &[u8],
    manifest: &NodeModuleManifestV2,
    api: Option<&ObjectApi>,
) -> Result<ValidatedNodeV2Module, ModuleError> {
    if raw_wasm.len() > MAX_NODE_V2_MODULE_BYTES {
        return Err(ModuleError::new(
            ModuleErrorKind::Budget,
            "raw module exceeds 8 MiB",
        ));
    }
    if !Parser::is_core_wasm(raw_wasm) {
        return Err(ModuleError::new(
            ModuleErrorKind::Profile,
            "expected a core WASM module",
        ));
    }
    manifest.validate()?;
    let manifest_bytes = serde_json_canonicalizer::to_vec(manifest)
        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?;
    if manifest_bytes.len() > MAX_NODE_V2_MANIFEST_BYTES {
        return Err(ModuleError::new(
            ModuleErrorKind::Budget,
            "cell.node.v2 manifest exceeds 512 KiB",
        ));
    }
    let mut out = wasm_encoder::Module::new();
    let mut parser = Parser::new(0);
    parser.set_features(scalar_features());
    for payload in parser.parse_all(raw_wasm) {
        let payload = payload?;
        if let Some((id, range)) = payload.as_section() {
            if let Payload::CustomSection(custom) = &payload
                && matches!(custom.name(), NODE_V2_SECTION_NAME | OBJECT_SECTION)
            {
                return Err(ModuleError::new(
                    ModuleErrorKind::Section,
                    "input module already contains a cell.node.v2 or object section",
                ));
            }
            let start = usize::try_from(range.start).map_err(|_| {
                ModuleError::new(ModuleErrorKind::Budget, "section offset overflow")
            })?;
            let end = usize::try_from(range.end).map_err(|_| {
                ModuleError::new(ModuleErrorKind::Budget, "section offset overflow")
            })?;
            let data = raw_wasm.get(start..end).ok_or_else(|| {
                ModuleError::new(ModuleErrorKind::Malformed, "invalid section range")
            })?;
            out.section(&RawSection { id, data });
        }
    }
    out.section(&CustomSection {
        name: std::borrow::Cow::Borrowed(NODE_V2_SECTION_NAME),
        data: std::borrow::Cow::Owned(manifest_bytes),
    });
    if let Some(api) = api {
        let bytes = serde_json_canonicalizer::to_vec(api)
            .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?;
        out.section(&CustomSection {
            name: OBJECT_SECTION.into(),
            data: bytes.into(),
        });
    }
    ValidatedNodeV2Module::validate(Arc::from(out.finish()))
}

/// Unified host capability gate for `cell.node.v2` modules.
/// Replaces separate per-domain WASM host adapters (`controlled_host`, `controlled_number`,
/// `controlled_animator`, `buffer`) with one orthogonal capability interface.
pub trait CapabilityGate {
    fn on_bytes_read(&mut self, _handle: u32, _offset: u32, _len: u32) -> Result<Vec<u8>, String> {
        Err("bytes capability not granted".into())
    }
    fn on_bytes_write(&mut self, _data: &[u8]) -> Result<u32, String> {
        Err("bytes capability not granted".into())
    }
    fn on_progress(&mut self, _fraction: f32, _label: &str) -> Result<(), String> {
        Err("progress capability not granted".into())
    }
    fn on_bound_object_call(
        &mut self,
        _operation: &str,
        _args: &[cell_blueprint_function::node_v2::FrameValue],
    ) -> Result<Vec<cell_blueprint_function::node_v2::FrameValue>, String> {
        Err("bound object capability not granted".into())
    }
}

/// Default deny-all gate for pure / host-free `cell.node.v2` modules.
#[derive(Default)]
pub struct DenyAllCapabilityGate;
impl CapabilityGate for DenyAllCapabilityGate {}

impl CapabilityGate for Box<dyn CapabilityGate> {
    fn on_bytes_read(&mut self, handle: u32, offset: u32, len: u32) -> Result<Vec<u8>, String> {
        (**self).on_bytes_read(handle, offset, len)
    }
    fn on_bytes_write(&mut self, data: &[u8]) -> Result<u32, String> {
        (**self).on_bytes_write(data)
    }
    fn on_progress(&mut self, fraction: f32, label: &str) -> Result<(), String> {
        (**self).on_progress(fraction, label)
    }
    fn on_bound_object_call(
        &mut self,
        operation: &str,
        args: &[cell_blueprint_function::node_v2::FrameValue],
    ) -> Result<Vec<cell_blueprint_function::node_v2::FrameValue>, String> {
        (**self).on_bound_object_call(operation, args)
    }
}

crate::section::object_struct! {
    #[derive(Eq)]
    pub struct NodeModuleManifestV2 {
        pub profile: String,
        pub capabilities: Vec<Capability>,
        pub nodes: Vec<NodeContractV2>,
    }
}

impl NodeModuleManifestV2 {
    pub fn validate(&self) -> Result<(), ModuleError> {
        if self.profile != UNIFIED_NODE_V2_PROFILE {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "manifest profile must be cell.node.v2",
            ));
        }
        if self.nodes.is_empty() || self.nodes.len() > 256 {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "manifest must declare 1..=256 nodes",
            ));
        }
        cell_blueprint_function::node_v2::validate_capabilities(&self.capabilities)
            .map_err(|e| ModuleError::new(ModuleErrorKind::Contract, e.to_string()))?;
        let mut seen_ids = BTreeSet::new();
        for node in &self.nodes {
            node.validate()
                .map_err(|e| ModuleError::new(ModuleErrorKind::Contract, e.to_string()))?;
            if !seen_ids.insert(node.id.as_str()) {
                return Err(ModuleError::new(
                    ModuleErrorKind::Contract,
                    "duplicate node id in cell.node.v2 manifest",
                ));
            }
            for cap in &node.capabilities {
                if !self.capabilities.contains(cap) {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Contract,
                        "node requires a capability not declared by the module manifest",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct ValidatedNodeV2Module {
    bytes: Arc<[u8]>,
    digest: String,
    manifest: NodeModuleManifestV2,
    object: Option<ObjectApi>,
    #[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
    worker_check: Result<(), &'static str>,
}

impl ValidatedNodeV2Module {
    pub fn validate(bytes: Arc<[u8]>) -> Result<Self, ModuleError> {
        if bytes.len() > MAX_NODE_V2_MODULE_BYTES {
            return Err(ModuleError::new(
                ModuleErrorKind::Budget,
                "cell.node.v2 module exceeds 8 MiB",
            ));
        }
        let mut manifest: Option<NodeModuleManifestV2> = None;
        let mut object = None;
        let mut memory_count = 0usize;
        let mut exports = BTreeMap::new();
        let mut imports = Vec::new();
        let mut parser = Parser::new(0);
        parser.set_features(scalar_features());

        for payload in parser.parse_all(&bytes) {
            match payload? {
                Payload::Version { encoding, .. } => {
                    if encoding != wasmparser::Encoding::Module {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Profile,
                            "only core WASM modules are supported",
                        ));
                    }
                }
                Payload::StartSection { .. } => {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Profile,
                        "start section is forbidden in cell.node.v2",
                    ));
                }
                Payload::MemorySection(reader) => {
                    for mem in reader {
                        let mem = mem?;
                        memory_count += 1;
                        if mem.memory64 || mem.shared {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Profile,
                                "memory64 and shared memory are forbidden",
                            ));
                        }
                        if mem.maximum.is_none_or(|max| max > 512) {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Budget,
                                "memory maximum must be explicitly bounded to <= 512 pages (32 MiB)",
                            ));
                        }
                    }
                }
                Payload::ImportSection(reader) => {
                    for import in reader.into_imports() {
                        let import = import?;
                        let key = (import.module, import.name);
                        if !matches!(import.ty, TypeRef::Func(_)) || imports.contains(&key) {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Profile,
                                "host imports must be unique functions",
                            ));
                        }
                        // Four host operations exist. Bound the list even before validation.
                        if imports.len() >= 4 {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Profile,
                                "too many cell.node.v2 host imports",
                            ));
                        }
                        imports.push(key);
                    }
                }
                Payload::ExportSection(reader) => {
                    for export in reader {
                        let export = export?;
                        if matches!(
                            export.name,
                            "memory"
                                | "cell_node_v2_abi_version"
                                | "cell_node_v2_alloc"
                                | "cell_node_v2_invoke"
                        ) {
                            exports.insert(export.name, (export.kind, export.index));
                        }
                    }
                }
                Payload::CustomSection(custom) if custom.name() == NODE_V2_SECTION_NAME => {
                    if manifest.is_some() {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Section,
                            "duplicate cell.node.v2 manifest section",
                        ));
                    }
                    if custom.data().len() > MAX_NODE_V2_MANIFEST_BYTES {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Budget,
                            "cell.node.v2 manifest exceeds 512 KiB",
                        ));
                    }
                    let decoded: NodeModuleManifestV2 = serde_json::from_slice(custom.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?;
                    decoded.validate()?;
                    manifest = Some(decoded);
                }
                Payload::CustomSection(custom) if custom.name() == OBJECT_SECTION => {
                    if object.is_some() || custom.data().len() > MAX_NODE_V2_MANIFEST_BYTES {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Section,
                            "duplicate or oversized object API",
                        ));
                    }
                    let api: ObjectApi = serde_json::from_slice(custom.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?;
                    if serde_json_canonicalizer::to_vec(&api)
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?
                        != custom.data()
                    {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Section,
                            "object API must be canonical",
                        ));
                    }
                    object = Some(api);
                }
                Payload::CustomSection(custom) if custom.name().starts_with("cell.") => {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "unexpected Cell custom section in unified node module",
                    ));
                }
                _ => {}
            }
        }

        let validated = Validator::new_with_features(scalar_features())
            .validate_all(&bytes)
            .map_err(|e| ModuleError::new(ModuleErrorKind::Profile, e.to_string()))?;

        let manifest = manifest.ok_or_else(|| {
            ModuleError::new(
                ModuleErrorKind::Section,
                "missing cell.node.v2 manifest section",
            )
        })?;
        if let Some(api) = &object
            && (object_manifest(api)? != manifest || !imports.is_empty())
        {
            return Err(ModuleError::new(
                ModuleErrorKind::Contract,
                "object API differs from physical node layout or has imports",
            ));
        }
        if memory_count != 1 {
            return Err(ModuleError::new(
                ModuleErrorKind::Profile,
                "cell.node.v2 requires exactly one defined linear memory",
            ));
        }

        // Only index functions from the validated module. Every host operation and
        // guest entry point returns exactly one i32, regardless of guest language.
        let types = validated.as_ref();
        // A browser Worker has no StoreLimits callback. Check the validated
        // table shape once, before a portable object can enter a project.
        let worker_check = if !imports.is_empty() {
            Err("node Worker forbids imports")
        } else if types.table_count() > 1 {
            Err("node Worker allows at most one table")
        } else if types.table_count() == 1
            && types
                .table_at(0)
                .maximum
                .is_none_or(|max| max > crate::profile::MAX_TABLE_ELEMENTS)
        {
            Err("node Worker table must be bounded to 4096 entries")
        } else {
            Ok(())
        };
        if object.is_some()
            && let Err(reason) = worker_check
        {
            return Err(ModuleError::new(ModuleErrorKind::Budget, reason));
        }
        let signature_matches = |index: u32, params: &[wasmparser::ValType]| {
            let ty = types[types.core_function_at(index)].unwrap_func();
            ty.params() == params && ty.results() == [I32]
        };
        for (index, &(module, name)) in imports.iter().enumerate() {
            let caps = &manifest.capabilities;
            let params: &[wasmparser::ValType] = match (module, name) {
                ("cell.cap.bytes", "read") if caps.contains(&Capability::Bytes) => &[I32; 4],
                ("cell.cap.bytes", "write") if caps.contains(&Capability::Bytes) => &[I32; 2],
                ("cell.cap.progress", "report") if caps.contains(&Capability::Progress) => {
                    &[F32, I32, I32]
                }
                ("cell.cap.object", "call")
                    if caps
                        .iter()
                        .any(|cap| matches!(cap, Capability::BoundObject(_))) =>
                {
                    &[I32; 4]
                }
                _ => {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Profile,
                        "unknown or undeclared cell.node.v2 host operation",
                    ));
                }
            };
            if !signature_matches(index as u32, params) {
                return Err(ModuleError::new(
                    ModuleErrorKind::Profile,
                    format!("wrong signature for host import `{module}.{name}`"),
                ));
            }
        }
        if exports.get("memory") != Some(&(ExternalKind::Memory, 0)) {
            return Err(ModuleError::new(
                ModuleErrorKind::Profile,
                "missing memory export",
            ));
        }
        for (name, params) in [
            ("cell_node_v2_abi_version", &[][..]),
            ("cell_node_v2_alloc", &[I32][..]),
            ("cell_node_v2_invoke", &[I32; 4][..]),
        ] {
            if !matches!(exports.get(name), Some(&(ExternalKind::Func, index))
                if index >= imports.len() as u32 && signature_matches(index, params))
            {
                return Err(ModuleError::new(
                    ModuleErrorKind::Profile,
                    format!("missing or mismatched guest export `{name}`"),
                ));
            }
        }

        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        Ok(Self {
            bytes,
            digest,
            manifest,
            object,
            #[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
            worker_check,
        })
    }

    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn object_api(&self) -> Option<&ObjectApi> {
        self.object.as_ref()
    }

    pub fn manifest(&self) -> &NodeModuleManifestV2 {
        &self.manifest
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
pub mod native_executor;

#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
pub mod web_executor;

#[cfg(test)]
mod tests;
